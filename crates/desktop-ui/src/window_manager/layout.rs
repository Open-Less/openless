//! Unified capsule layout metrics shared across macOS, Windows, and Linux.
//!
//! All capsule dimensions (Classic pill, Siri shimmer pill, buttons, icons, status text,
//! badges, rear satellite, picker menu, transcript rail, and stage window) derive from a
//! single `CapsuleMetrics` snapshot so font/app scaling (including `0.80`, `0.90`, `1.00`,
//! `1.10`, and Windows accessibility `TextScaleFactor`) never clips or deforms controls.

pub(crate) const MIN_CAPSULE_SCALE: f32 = 0.75;
pub(crate) const MAX_CAPSULE_SCALE: f32 = 1.50;

/// Base stage width at 1.0x scale (kept identical to legacy 460px at 1.0x).
pub(crate) const BASE_STAGE_WIDTH: f32 = 460.0;
pub(crate) const BASE_STAGE_HEIGHT: f32 = 172.0;

/// Parses the persisted UI scale token (`"small"`, `"medium"`, `"large"`, or numeric `"0.80"` / `"80%"`).
pub(crate) fn parse_ui_scale(scale: &str) -> f32 {
    match scale.trim() {
        "small" => 0.9,
        "medium" => 1.0,
        "large" => 1.1,
        raw => {
            if let Some(pct) = raw.strip_suffix('%')
                && let Ok(value) = pct.trim().parse::<f32>()
                && value.is_finite()
                && value > 0.0
            {
                return (value / 100.0).clamp(MIN_CAPSULE_SCALE, MAX_CAPSULE_SCALE);
            }
            if let Ok(value) = raw.parse::<f32>()
                && value.is_finite()
                && value > 0.0
            {
                return value.clamp(MIN_CAPSULE_SCALE, MAX_CAPSULE_SCALE);
            }
            1.1
        }
    }
}

/// Combines app UI scale and OS system text scale into a bounded effective capsule scale.
///
/// The desktop app defaults to `scale = "large"` (`1.1`) for the main workspace while the
/// floating capsule historically rendered at `1.0` unless explicitly scaled. To preserve
/// crisp 1:1 visual parity when the user hasn't shrunk/enlarged beyond default while still
/// honoring small/0.80 scaling and Windows `TextScaleFactor` (>1.0 or <1.0), both factors
/// are multiplied and clamped cleanly into `[0.75, 1.50]`.
pub(crate) fn combine_capsule_scale(app_scale: f32, system_text_scale: f32) -> f32 {
    let app = if app_scale.is_finite() && app_scale > 0.0 {
        app_scale
    } else {
        1.0
    };
    let sys = if system_text_scale.is_finite() && system_text_scale > 0.0 {
        system_text_scale
    } else {
        1.0
    };
    (app * sys).clamp(MIN_CAPSULE_SCALE, MAX_CAPSULE_SCALE)
}

fn round_even(value: f32) -> f32 {
    (value / 2.0).round() * 2.0
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CapsuleMetrics {
    pub scale: f32,
    pub rem_size: f32,

    // Shared controls & typography
    pub button_size: f32,
    pub button_inset: f32,
    pub confirm_icon: f32,
    pub cancel_icon: f32,
    pub status_font: f32,
    pub status_line_height: f32,
    pub status_pad_x: f32,
    pub status_marquee_gap: f32,

    // Classic pill
    pub classic_border: f32,
    pub classic_pill_height: f32,
    pub classic_recording_width: f32,
    pub classic_warming_width: f32,
    pub classic_leaving_width: f32,
    pub classic_wave_width: f32,
    pub classic_wave_height: f32,
    pub classic_wave_bar_width: f32,
    pub classic_wave_bar_pitch: f32,

    // Siri pill (#1657)
    pub siri_rim: f32,
    pub siri_inner_border: f32,
    pub siri_pill_height: f32,
    pub siri_button_inset: f32,
    pub siri_recording_width: f32,
    pub siri_warming_width: f32,
    pub siri_leaving_width: f32,
    pub siri_wave_width: f32,
    pub siri_wave_height: f32,
    pub siri_orb_size: f32,
    pub siri_orb_left: f32,
    pub siri_status_left_with_orb: f32,
    pub siri_status_inset_with_orb: f32,
    pub siri_status_inset: f32,

    // Selection notice pill
    pub selection_height: f32,
    pub selection_font: f32,
    pub selection_line_height: f32,
    pub selection_icon: f32,
    pub selection_pad_x: f32,
    pub selection_gap: f32,
    pub selection_min_width: f32,
    pub selection_max_width: f32,

    // Badges, rear satellite, picker & transcript rail
    pub badge_height: f32,
    pub badge_pad_x: f32,
    pub badge_gap: f32,
    pub badge_icon: f32,
    pub badge_chev: f32,
    pub badge_max_width: f32,
    pub badge_error_max_width: f32,
    pub badge_row_max_width: f32,
    pub badge_y_base: f32,
    pub badge_y_rail: f32,
    pub badge_y_aurora: f32,

    pub rear_height: f32,
    pub rear_font: f32,
    pub rear_min_width: f32,
    pub rear_max_width: f32,
    pub rear_bottom: f32,

    pub picker_width: f32,
    pub picker_row_height: f32,
    pub picker_max_height: f32,
    pub picker_bottom: f32,
    pub picker_icon: f32,

    pub rail_height: f32,
    pub rail_bottom: f32,

    // Stage window bounds
    pub stage_bottom_pad: f32,
    pub stage_width: f32,
    pub stage_height: f32,
    pub aurora_stage_height: f32,
}

impl CapsuleMetrics {
    pub(crate) fn for_scale(raw_scale: f32) -> Self {
        let scale = if raw_scale.is_finite() && raw_scale > 0.0 {
            raw_scale.clamp(MIN_CAPSULE_SCALE, MAX_CAPSULE_SCALE)
        } else {
            1.0
        };
        let rem_size = 16.0 * scale;

        // Even button diameter keeps circular geometry & centered icons crisp on integer pixels.
        let button_size = round_even(24.0 * scale).max(18.0);
        let button_inset = (3.0 * scale).round().max(2.0);
        let confirm_icon = (17.0 * scale).round().clamp(12.0, button_size - 4.0);
        let cancel_icon = (15.0 * scale).round().clamp(11.0, button_size - 6.0);

        let status_font = (12.0 * scale).clamp(10.0, 18.0);
        let status_line_height = (status_font * 1.32).ceil();
        let status_pad_x = (12.0 * scale).round().max(8.0);
        let status_marquee_gap = (26.0 * scale).round().max(18.0);

        // Classic pill: inner height = classic_pill_height - 2 * classic_border.
        let classic_border = 1.0;
        let min_classic_height =
            (button_size + 2.0 * (classic_border + button_inset)).max(status_line_height + 6.0);
        let classic_pill_height = round_even(32.0 * scale).max(min_classic_height.ceil());

        let classic_wave_width = (40.0 * scale).round().max(32.0);
        let classic_wave_height = (18.0 * scale)
            .round()
            .clamp(12.0, (classic_pill_height - 2.0 * classic_border - 6.0).max(12.0));
        let classic_wave_bar_width = (1.5 * scale).clamp(1.2, 2.25);
        let classic_wave_bar_pitch = (3.5 * scale).clamp(2.8, 5.25);

        let min_classic_recording = 2.0 * (classic_border + button_inset + button_size)
            + classic_wave_width
            + (12.0 * scale).round().max(8.0);
        let classic_recording_width = (116.0 * scale).round().max(min_classic_recording);
        let classic_warming_width = (68.0 * scale)
            .round()
            .max(classic_wave_width + 2.0 * status_pad_x);
        let classic_leaving_width = (68.0 * scale).round().max(56.0);

        // Siri pill (#1657): inner glass box has inset `siri_rim` + 1px inner border.
        let siri_rim = ((1.5 * scale) * 2.0).round() / 2.0;
        let siri_rim = siri_rim.clamp(1.0, 2.5);
        let siri_inner_border = 1.0;
        let siri_button_inset = (button_inset - siri_rim).max(1.0);
        let min_siri_height = (button_size + 2.0 * (siri_rim + siri_inner_border + siri_button_inset))
            .max(status_line_height + 2.0 * (siri_rim + siri_inner_border) + 4.0);
        let siri_pill_height = classic_pill_height.max(round_even(min_siri_height.ceil()));
        let siri_inner_height = (siri_pill_height - 2.0 * (siri_rim + siri_inner_border)).max(16.0);

        let siri_wave_width = (88.0 * scale).round().max(64.0);
        let siri_wave_height = (24.0 * scale).round().clamp(16.0, siri_inner_height);
        let min_siri_recording = 2.0 * (siri_rim + siri_inner_border + siri_button_inset + button_size)
            + siri_wave_width
            + (4.0 * scale).round().max(4.0);
        let siri_recording_width = (148.0 * scale).round().max(min_siri_recording);
        let siri_warming_width = (104.0 * scale)
            .round()
            .max((siri_wave_width * 0.85).ceil() + 2.0 * (siri_rim + siri_inner_border + 6.0));
        let siri_leaving_width = (80.0 * scale).round().max(64.0);

        let siri_orb_size = (18.0 * scale)
            .round()
            .clamp(14.0, (siri_inner_height - 2.0).max(14.0));
        let siri_orb_left = (10.0 * scale).round().max(7.0);
        let siri_orb_gap = (3.0 * scale).round().max(3.0);
        let siri_status_left_with_orb = siri_orb_left + siri_orb_size + siri_orb_gap;
        let siri_status_inset = status_pad_x * 2.0;
        let siri_status_inset_with_orb = siri_status_left_with_orb + status_pad_x;

        // Selection notice pill
        let selection_font = (13.0 * scale).clamp(11.0, 19.0);
        let selection_line_height = (selection_font * 1.32).ceil();
        let selection_height = (34.0 * scale).round().max(selection_line_height + 12.0);
        let selection_icon = (14.0 * scale).round().clamp(12.0, selection_height - 10.0);
        let selection_pad_x = (14.0 * scale).round().max(10.0);
        let selection_gap = (8.0 * scale).round().max(6.0);
        let selection_min_width = classic_recording_width;
        let selection_max_width = (360.0 * scale.max(1.0)).round();

        // Stage & vertical stacking (preserve exact 1.0x coordinates: bottom_pad=16, pill=32,
        // rear=44, picker=54, rail=72/h=52, badge=72/132/134, stage=460x172, aurora=188).
        let stage_bottom_pad = (16.0 * scale).round().max(14.0);
        let pill_top = stage_bottom_pad + siri_pill_height.max(classic_pill_height);

        let rail_height = (52.0 * scale).round().max(44.0);
        let rail_gap = (24.0 * scale).round().max(18.0);
        let rail_bottom = pill_top + rail_gap;

        let badge_height = (28.0 * scale).round().max(status_line_height + 8.0);
        let badge_pad_x = (10.0 * scale).round().max(8.0);
        let badge_gap = (5.0 * scale).round().max(4.0);
        let badge_icon = (13.0 * scale).round().max(11.0);
        let badge_chev = (11.0 * scale).round().max(9.0);
        let badge_max_width = (170.0 * scale.max(1.0)).round();
        let badge_error_max_width = (260.0 * scale.max(1.0)).round();

        let badge_y_base = rail_bottom;
        let badge_y_rail = rail_bottom + rail_height + (8.0 * scale).round().max(6.0);
        let badge_y_aurora = (134.0 * scale.max(1.0)).round().max(pill_top + 78.0);

        let rear_font = (10.0 * scale).clamp(9.0, 15.0);
        let rear_height = (22.0 * scale).round().max((rear_font * 1.32).ceil() + 6.0);
        let rear_min_width = (60.0 * scale).round().max(52.0);
        let rear_max_width = (96.0 * scale.max(1.0)).round();
        let rear_bottom = pill_top - (4.0 * scale).round();

        let picker_width = (218.0 * scale.max(0.9)).round();
        let picker_row_height = (29.0 * scale).round().max(status_line_height + 10.0);
        let picker_max_height = (114.0 * scale.max(0.95)).round();
        let picker_bottom = pill_top + (6.0 * scale).round().max(4.0);
        let picker_icon = (12.0 * scale).round().max(10.0);

        let stage_width = (BASE_STAGE_WIDTH * scale.max(1.0)).ceil();
        let badge_row_max_width = (stage_width - 16.0).max(200.0);
        let min_stage_height = (badge_y_rail + badge_height + 12.0)
            .max(picker_bottom + picker_max_height + 4.0);
        let stage_height = (BASE_STAGE_HEIGHT * scale.max(1.0))
            .ceil()
            .max(min_stage_height.ceil());
        let aurora_stage_height = (188.0 * scale.max(1.0))
            .ceil()
            .max((badge_y_aurora + badge_height + 16.0).ceil());

        Self {
            scale,
            rem_size,
            button_size,
            button_inset,
            confirm_icon,
            cancel_icon,
            status_font,
            status_line_height,
            status_pad_x,
            status_marquee_gap,
            classic_border,
            classic_pill_height,
            classic_recording_width,
            classic_warming_width,
            classic_leaving_width,
            classic_wave_width,
            classic_wave_height,
            classic_wave_bar_width,
            classic_wave_bar_pitch,
            siri_rim,
            siri_inner_border,
            siri_pill_height,
            siri_button_inset,
            siri_recording_width,
            siri_warming_width,
            siri_leaving_width,
            siri_wave_width,
            siri_wave_height,
            siri_orb_size,
            siri_orb_left,
            siri_status_left_with_orb,
            siri_status_inset_with_orb,
            siri_status_inset,
            selection_height,
            selection_font,
            selection_line_height,
            selection_icon,
            selection_pad_x,
            selection_gap,
            selection_min_width,
            selection_max_width,
            badge_height,
            badge_pad_x,
            badge_gap,
            badge_icon,
            badge_chev,
            badge_max_width,
            badge_error_max_width,
            badge_row_max_width,
            badge_y_base,
            badge_y_rail,
            badge_y_aurora,
            rear_height,
            rear_font,
            rear_min_width,
            rear_max_width,
            rear_bottom,
            picker_width,
            picker_row_height,
            picker_max_height,
            picker_bottom,
            picker_icon,
            rail_height,
            rail_bottom,
            stage_bottom_pad,
            stage_width,
            stage_height,
            aurora_stage_height,
        }
    }

    #[cfg(test)]
    pub(crate) fn classic_inner_height(self) -> f32 {
        (self.classic_pill_height - 2.0 * self.classic_border).max(1.0)
    }

    #[cfg(test)]
    pub(crate) fn siri_inner_height(self) -> f32 {
        (self.siri_pill_height - 2.0 * (self.siri_rim + self.siri_inner_border)).max(1.0)
    }

    /// Computes horizontal button inset inside the Classic pill so controls never slide
    /// negative or clip against the rounded border even while pill width is transitioning.
    pub(crate) fn classic_control_inset(self, current_width: f32, shift: f32) -> f32 {
        let centered = self.button_inset + (current_width - self.classic_recording_width) * 0.5;
        (centered - shift).max(self.button_inset)
    }

    /// Computes horizontal button inset inside Siri's `#siri-glass` container without clipping.
    pub(crate) fn siri_control_inset(self, shift: f32) -> f32 {
        (self.siri_button_inset - shift).max(1.0)
    }

    /// Computes target pill width for non-recording error/status messages with guaranteed padding.
    pub(crate) fn error_pill_width(self, is_siri: bool, advance: f32, empty_transcript: bool) -> f32 {
        let base = if is_siri {
            self.siri_recording_width
        } else {
            self.classic_recording_width
        };
        let extra = if is_siri {
            (36.0 * self.scale).ceil().max(28.0)
        } else {
            (28.0 * self.scale).ceil().max(22.0)
        };
        let max_w = if empty_transcript {
            self.badge_row_max_width
        } else {
            (300.0 * self.scale.max(1.0))
                .round()
                .min(self.badge_row_max_width)
        };
        (advance.ceil() + extra).clamp(base, max_w.max(base))
    }

    /// Computes target width for the selection-polish status notice pill.
    pub(crate) fn selection_notice_width(self, text_width: f32) -> f32 {
        let chrome = self.selection_pad_x * 2.0 + self.selection_icon + self.selection_gap + 12.0;
        let max_w = self.selection_max_width.min(self.badge_row_max_width);
        (text_width.ceil() + chrome).clamp(self.selection_min_width, max_w.max(self.selection_min_width))
    }
}

impl Default for CapsuleMetrics {
    fn default() -> Self {
        Self::for_scale(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_100_preserves_exact_legacy_and_siri_geometry() {
        let m = CapsuleMetrics::for_scale(1.0);
        assert_eq!(m.classic_pill_height, 32.0);
        assert_eq!(m.classic_recording_width, 116.0);
        assert_eq!(m.siri_pill_height, 32.0);
        assert_eq!(m.siri_recording_width, 148.0);
        assert_eq!(m.button_size, 24.0);
        assert_eq!(m.confirm_icon, 17.0);
        assert_eq!(m.cancel_icon, 15.0);
        assert_eq!(m.siri_rim, 1.5);
        assert_eq!(m.siri_orb_size, 18.0);
        assert_eq!(m.badge_y_base, 72.0);
        assert_eq!(m.badge_y_rail, 132.0);
        assert_eq!(m.badge_y_aurora, 134.0);
        assert_eq!(m.picker_bottom, 54.0);
        assert_eq!(m.rear_bottom, 44.0);
        assert_eq!(m.stage_width, 460.0);
        assert_eq!(m.stage_height, 172.0);
        assert_eq!(m.aurora_stage_height, 188.0);
    }

    #[test]
    fn controls_icons_and_text_never_clip_across_scales_including_080() {
        for scale in [0.75_f32, 0.80, 0.85, 0.90, 1.00, 1.10, 1.25, 1.50] {
            let m = CapsuleMetrics::for_scale(scale);
            // Buttons fit strictly inside Classic and Siri inner heights.
            assert!(
                m.button_size + 2.0 <= m.classic_inner_height(),
                "scale={scale}: button {} overflows classic inner height {}",
                m.button_size,
                m.classic_inner_height()
            );
            assert!(
                m.button_size + 2.0 <= m.siri_inner_height(),
                "scale={scale}: button {} overflows siri inner height {}",
                m.button_size,
                m.siri_inner_height()
            );
            // Icons fit strictly inside buttons with clear breathing room.
            assert!(
                m.confirm_icon + 4.0 <= m.button_size,
                "scale={scale}: confirm icon {} clips inside button {}",
                m.confirm_icon,
                m.button_size
            );
            assert!(
                m.cancel_icon + 6.0 <= m.button_size,
                "scale={scale}: cancel icon {} clips inside button {}",
                m.cancel_icon,
                m.button_size
            );
            // Status line height fits inside both pills without vertical clipping.
            assert!(
                m.status_line_height <= m.classic_inner_height(),
                "scale={scale}: status line {} clips in classic inner {}",
                m.status_line_height,
                m.classic_inner_height()
            );
            assert!(
                m.status_line_height <= m.siri_inner_height(),
                "scale={scale}: status line {} clips in siri inner {}",
                m.status_line_height,
                m.siri_inner_height()
            );
            // Horizontal buttons + waveform never collide inside either pill.
            let classic_inner_w = m.classic_recording_width - 2.0 * m.classic_border;
            assert!(
                2.0 * (m.button_inset + m.button_size) + m.classic_wave_width < classic_inner_w,
                "scale={scale}: classic buttons collide with waveform"
            );
            let siri_inner_w =
                m.siri_recording_width - 2.0 * (m.siri_rim + m.siri_inner_border);
            assert!(
                2.0 * (m.siri_button_inset + m.button_size) + m.siri_wave_width < siri_inner_w,
                "scale={scale}: siri buttons collide with waveform"
            );
            // Button inset never turns negative during width transitions.
            assert!(m.classic_control_inset(m.classic_warming_width, 6.0) >= m.button_inset);
            assert!(m.siri_control_inset(6.0) >= 1.0);
            // Stage height fits badges and picker menu completely.
            assert!(m.badge_y_rail + m.badge_height <= m.stage_height);
            assert!(m.picker_bottom + m.picker_max_height <= m.stage_height);
            assert!(m.badge_y_aurora + m.badge_height <= m.aurora_stage_height);
            // Siri bottom halo clearance (14px) preserved.
            assert!(m.stage_bottom_pad >= 14.0);
        }
    }

    #[test]
    fn parse_ui_scale_handles_named_and_numeric_values() {
        assert_eq!(parse_ui_scale("small"), 0.9);
        assert_eq!(parse_ui_scale("medium"), 1.0);
        assert_eq!(parse_ui_scale("large"), 1.1);
        assert_eq!(parse_ui_scale("0.80"), 0.8);
        assert_eq!(parse_ui_scale("80%"), 0.8);
        assert_eq!(parse_ui_scale("invalid"), 1.1);
    }
}
