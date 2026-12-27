use crate::motion::{EASE_IN, EASE_IN_OUT, EASE_OUT, EASE_OUT_STRONG, SM, config};
use openless_capsule::{
    Frame,
    motion::{ProcessingSweep, Tween, Waveform},
};

/// Capsule-local transition durations kept snappy for instant open feel while
/// finishing exits strictly inside `capsule/mod.rs`'s `TOOLBAR_EXIT_MS + 16ms` window close.
pub(super) const CAPSULE_OPEN_OPACITY_MS: f32 = 110.;
pub(super) const CAPSULE_OPEN_TRANSFORM_MS: f32 = 130.;
pub(super) const CAPSULE_EXIT_MS: f32 = 120.;
const _: () = assert!(CAPSULE_EXIT_MS <= crate::motion::TOOLBAR_EXIT_MS);
pub(super) const CAPSULE_WIDTH_MS: f32 = 180.;
pub(super) const CAPSULE_CONTENT_MS: f32 = 150.;
pub(super) const CAPSULE_CONTROLS_MS: f32 = 130.;
pub(super) const CAPSULE_ACTIONS_MS: f32 = 120.;
pub(super) const CAPSULE_STATUS_MS: f32 = 120.;
pub(super) const POPOVER_OPEN_MS: f32 = 120.;
pub(super) const POPOVER_EXIT_MS: f32 = 100.;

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
    pub(super) fn starts_with_controls(frame: &Frame) -> bool {
        frame.state.phase == "recording"
            && (frame.state.warming || (frame.interactive && frame.sequence != 0))
    }

    pub fn handoff(&mut self, old: &Self, now: f64) {
        self.initial = false;
        self.width.jump(old.width.value(now));
        self.opacity.jump(old.opacity.value(now));
        self.presence.jump(old.presence.value(now));
        self.entrance.jump(old.entrance.value(now));
        self.layer.jump(old.layer.value(now));
        self.actions.jump(old.actions.value(now));
        self.status.jump(old.status.value(now));
        self.badge_bottom.jump(old.badge_bottom.value(now));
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
        // Some hosts publish the first audio frame before the compositor
        // draws Starting. Do not animate from an invisible pill in that case.
        let show_controls = Self::starts_with_controls(frame);
        let layer = recording as u8 as f32;
        let controls = recording as u8 as f32;
        let exit = frame.leaving;
        let visible = (!exit) as u8 as f32;
        if self.initial || reduced {
            let was_initial = self.initial;
            self.initial = false;
            self.layer.jump(layer);
            self.actions.jump(controls);
            self.status.jump(1. - layer);
            if let Some(bottom) = badge {
                self.badge_bottom.jump(bottom)
            }
            if was_initial && !reduced {
                if frame.state.selection_polish || show_controls {
                    self.width.jump(width);
                    if show_controls && !exit {
                        self.entrance.jump(1.);
                        self.opacity.jump(visible);
                        self.presence.jump(visible);
                    }
                } else {
                    self.width.jump((width * 0.90).max(56.));
                }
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
                .set(now, width, seconds(CAPSULE_WIDTH_MS), 0., EASE_IN_OUT);
            self.opacity.set(
                now,
                visible,
                seconds(if exit {
                    CAPSULE_EXIT_MS
                } else {
                    CAPSULE_OPEN_OPACITY_MS
                }),
                0.,
                if exit { EASE_IN } else { EASE_OUT },
            );
            self.presence.set(
                now,
                visible,
                seconds(if exit {
                    CAPSULE_EXIT_MS
                } else {
                    CAPSULE_OPEN_TRANSFORM_MS
                }),
                0.,
                if exit { EASE_IN } else { EASE_OUT },
            );
            self.entrance
                .set(now, 1., seconds(CAPSULE_CONTROLS_MS), 0., EASE_OUT_STRONG);
            self.layer
                .set(now, layer, seconds(CAPSULE_CONTENT_MS), 0., EASE_OUT_STRONG);
            self.actions.set(
                now,
                controls,
                seconds(CAPSULE_ACTIONS_MS),
                if processing { seconds(30.) } else { 0. },
                EASE_OUT_STRONG,
            );
            self.status.set(
                now,
                1. - layer,
                seconds(CAPSULE_STATUS_MS),
                if recording { 0. } else { seconds(60.) },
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

#[cfg(test)]
mod tests {
    use super::*;
    use openless_capsule::{CapsulePopupState, ThemeMode, TranscriptStyle};

    fn frame(phase: &str, leaving: bool, selection_polish: bool) -> Frame {
        Frame {
            session_id: "s1".into(),
            sequence: 1,
            state: CapsulePopupState {
                phase: phase.into(),
                selection_polish,
                ..Default::default()
            },
            transcript: String::new(),
            show_transcript: false,
            transcript_hidden: false,
            transcript_font_size: 14.,
            transcript_style: TranscriptStyle::Default,
            processing_count: 0,
            processing_translation: false,
            processing_session_id: None,
            theme: ThemeMode::Light,
            leaving,
            interactive: !leaving && !selection_polish,
        }
    }

    #[test]
    fn handoff_preserves_mid_flight_values_without_initial_snap() {
        let mut old = Transition::default();
        let mut recording = frame("recording", false, false);
        recording.sequence = 0; // The preview retains its animated entrance.
        assert!(old.update(&recording, 0.0, 148., Some(72.), false));
        let processing = frame("transcribing", false, false);
        assert!(old.update(&processing, 0.04, 148., Some(132.), false));

        let now = 0.08;
        let expected_opacity = old.opacity.value(now);
        let expected_width = old.width.value(now);
        let expected_layer = old.layer.value(now);
        let expected_actions = old.actions.value(now);
        let expected_status = old.status.value(now);
        let expected_badge = old.badge_bottom.value(now);

        let mut next = Transition::default();
        next.handoff(&old, now);
        assert!(!next.initial);
        let _ = next.update(&recording, now, 148., Some(72.), false);
        assert_eq!(next.opacity.value(now), expected_opacity);
        assert_eq!(next.width.value(now), expected_width);
        assert_eq!(next.layer.value(now), expected_layer);
        assert_eq!(next.actions.value(now), expected_actions);
        assert_eq!(next.status.value(now), expected_status);
        assert_eq!(next.badge_bottom.value(now), expected_badge);
    }

    #[test]
    fn mid_flight_exit_reversal_is_continuous_and_finishes_within_dismiss_budget() {
        let mut tr = Transition::default();
        let mut open = frame("recording", false, false);
        open.sequence = 0;
        assert!(tr.update(&open, 0.0, 116., None, false));
        let at_flip = tr.opacity.value(0.04);
        assert!(at_flip > 0.0 && at_flip < 1.0);

        let leaving = frame("recording", true, false);
        assert!(tr.update(&leaving, 0.04, 68., None, false));
        assert_eq!(tr.opacity.value(0.04), at_flip);

        let back = tr.opacity.value(0.07);
        assert!(back < at_flip && back > 0.0);
        assert!(tr.update(&open, 0.07, 116., None, false));
        assert_eq!(tr.opacity.value(0.07), back);

        // Full exit completes well inside TOOLBAR_EXIT_MS (140ms) + 16ms close timer.
        assert!(!tr.update(&open, 0.30, 116., None, false));
        assert_eq!(tr.opacity.value(0.30), 1.0);
        assert!(tr.update(&leaving, 0.30, 68., None, false));
        let exit_end = 0.30 + f64::from(CAPSULE_EXIT_MS) * 0.001;
        assert_eq!(tr.opacity.value(exit_end), 0.0);
        assert!(!tr.opacity.active(exit_end));
    }

    #[test]
    fn selection_notice_starts_at_target_width_and_reduced_motion_lands_immediately() {
        let mut notice = Transition::default();
        let sel = frame("polishing", false, true);
        let _ = notice.update(&sel, 0.0, 224., None, false);
        assert_eq!(notice.width.value(0.0), 224.);

        let mut reduced = Transition::default();
        let rec = frame("recording", false, false);
        assert!(!reduced.update(&rec, 0.0, 148., Some(72.), true));
        assert_eq!(reduced.width.value(0.0), 148.);
        assert_eq!(reduced.opacity.value(0.0), 1.0);
        assert_eq!(reduced.presence.value(0.0), 1.0);
    }

    #[test]
    fn audio_before_first_paint_still_opens_both_controls_at_full_width() {
        for width in [116., 148.] {
            let mut state = Transition::default();
            let ready = frame("recording", false, false);
            assert!(!state.update(&ready, 0., width, None, false));
            assert_eq!(state.width.value(0.), width);
            assert_eq!(state.opacity.value(0.), 1.);
            assert_eq!(state.actions.value(0.), 1.);
            assert_eq!(state.entrance.value(0.), 1.);
        }
    }

    #[test]
    fn warming_starts_at_full_recording_geometry_and_transitions_without_shift() {
        for width in [116., 148.] {
            let mut tr = Transition::default();
            let mut warming = frame("recording", false, false);
            warming.state.warming = true;
            assert!(!tr.update(&warming, 0.0, width, None, false));
            assert_eq!(tr.width.value(0.0), width);
            assert_eq!(tr.opacity.value(0.0), 1.0);
            assert_eq!(tr.presence.value(0.0), 1.0);
            assert_eq!(tr.layer.value(0.0), 1.0);
            assert_eq!(tr.actions.value(0.0), 1.0);
            assert_eq!(tr.entrance.value(0.0), 1.0);
            assert_eq!(tr.status.value(0.0), 0.0);

            // Moving from warming to ready at the same final width introduces no tween.
            let ready = frame("recording", false, false);
            assert!(!tr.update(&ready, 0.05, width, None, false));
            assert_eq!(tr.width.value(0.05), width);
            assert_eq!(tr.opacity.value(0.05), 1.0);
            assert_eq!(tr.presence.value(0.05), 1.0);
            assert_eq!(tr.actions.value(0.05), 1.0);
            assert_eq!(tr.entrance.value(0.05), 1.0);

            // Exit from warming still animates smoothly inside the dismiss budget.
            let mut leaving = frame("recording", true, false);
            leaving.state.warming = true;
            assert!(tr.update(&leaving, 0.10, 68., None, false));
            let mid_exit = tr.opacity.value(0.14);
            assert!(mid_exit > 0.0 && mid_exit < 1.0);
            let exit_end = 0.10 + f64::from(CAPSULE_EXIT_MS) * 0.001;
            assert_eq!(tr.opacity.value(exit_end), 0.0);
        }

        let mut reduced = Transition::default();
        let mut warming = frame("recording", false, false);
        warming.state.warming = true;
        assert!(!reduced.update(&warming, 0.0, 148., None, true));
        assert_eq!(reduced.width.value(0.0), 148.);
        assert_eq!(reduced.opacity.value(0.0), 1.0);
        assert_eq!(reduced.presence.value(0.0), 1.0);
        assert_eq!(reduced.actions.value(0.0), 1.0);
        assert_eq!(reduced.entrance.value(0.0), 1.0);

        let mut initial_leaving = Transition::default();
        let mut leaving_warm = frame("recording", true, false);
        leaving_warm.state.warming = true;
        let _ = initial_leaving.update(&leaving_warm, 0.0, 68., None, false);
        assert_eq!(initial_leaving.width.value(0.0), 68.);
        assert_eq!(initial_leaving.opacity.value(0.0), 0.0);
        assert_eq!(initial_leaving.presence.value(0.0), 0.0);
    }
}
