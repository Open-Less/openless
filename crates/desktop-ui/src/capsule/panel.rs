mod picker;
use super::transition::{POPOVER_EXIT_MS, POPOVER_OPEN_MS};
use super::{draw, siri};
use crate::motion;
use crate::window_manager::{self, CapsuleMetrics};
use crate::{Desktop, locale::Language, widgets::*};
use gpui::{prelude::*, *};
use openless_capsule::{Action, Frame, ThemeMode, motion::Presence};
use openless_core::{
    CapsuleStyle, DictationStyleSelection, SessionId, ports::CapsuleMenu as Picker,
};
use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;

/// Fully opaque flat surface colors for the floating capsule across Light and Dark themes.
/// Avoids translucent theme tokens (`Palette::subtle` is 0.16 alpha in dark mode) so no pill,
/// badge, hover, press, or picker surface ever turns transparent over the desktop wallpaper.
#[derive(Clone, Copy, Debug)]
pub(super) struct CapsuleColors {
    pub dark: bool,
    pub accent_text: Hsla,
    pub text: Hsla,
    pub secondary: Hsla,
    pub red: Hsla,
    pub pill_bg: Hsla,
    pub pill_border: Hsla,
    pub badge_bg: Hsla,
    pub badge_open: Hsla,
    pub badge_hover: Hsla,
    pub badge_active: Hsla,
    pub badge_border: Hsla,
    pub badge_open_border: Hsla,
    pub badge_error_bg: Hsla,
    pub badge_error_border: Hsla,
    pub picker_bg: Hsla,
    pub picker_border: Hsla,
    pub picker_row_bg: Hsla,
    pub picker_row_highlighted: Hsla,
    pub picker_row_hover: Hsla,
    pub picker_row_active: Hsla,
    pub rear_bg: Hsla,
    pub rear_border: Hsla,
    pub notice_bg: Hsla,
    pub notice_border: Hsla,
    pub notice_error_border: Hsla,
    pub control_cancel_bg: Hsla,
    pub control_cancel_hover: Hsla,
    pub control_cancel_active: Hsla,
    pub control_confirm_bg: Hsla,
    pub control_confirm_hover: Hsla,
    pub control_confirm_active: Hsla,
}

impl CapsuleColors {
    pub(super) fn for_theme(dark: bool) -> Self {
        let pair = |light, night| Hsla::from(rgb(if dark { night } else { light }));
        Self {
            dark,
            accent_text: pair(0x2563eb, 0x74b7ff),
            text: pair(0x3f3f46, 0xd4d4d8),
            secondary: pair(0x52525b, 0xa1a1aa),
            red: pair(0xdc353e, 0xfd8187),
            pill_bg: pair(0xffffff, 0x1c1c1f),
            pill_border: pair(0xd4d4d8, 0x3f3f46),
            badge_bg: pair(0xffffff, 0x1c1c1f),
            badge_open: pair(0xe5eeff, 0x253040),
            badge_hover: pair(0xeff4ff, 0x283344),
            badge_active: pair(0xdbeafe, 0x32455e),
            badge_border: pair(0xd4d4d8, 0x3f3f46),
            badge_open_border: pair(0x93c5fd, 0x4b7bb5),
            badge_error_bg: pair(0xfef2f2, 0x332023),
            badge_error_border: pair(0xfca5a5, 0x7f3a3e),
            picker_bg: pair(0xffffff, 0x1c1c1f),
            picker_border: pair(0xd4d4d8, 0x3f3f46),
            picker_row_bg: pair(0xffffff, 0x1c1c1f),
            picker_row_highlighted: pair(0xeff4ff, 0x263141),
            picker_row_hover: pair(0xe4edff, 0x2d3b4e),
            picker_row_active: pair(0xd4e4ff, 0x374c66),
            rear_bg: pair(0xf4f4f5, 0x2a2a2e),
            rear_border: pair(0xd4d4d8, 0x3f3f46),
            notice_bg: pair(0xfafafa, 0x1b222c),
            notice_border: pair(0xd4d4d8, 0x3b4656),
            notice_error_border: pair(0xfca5a5, 0x7f3a3e),
            control_cancel_bg: pair(0xebedf0, 0x343438),
            control_cancel_hover: pair(0xd8dde5, 0x45454a),
            control_cancel_active: pair(0xc5ccd6, 0x55555c),
            control_confirm_bg: pair(0x2563eb, 0x3b82f6),
            control_confirm_hover: pair(0x1d4ed8, 0x2563eb),
            control_confirm_active: pair(0x1e40af, 0x1d4ed8),
        }
    }
}

fn translation_badge_title(lang: Language, raw_target: Option<&str>) -> SharedString {
    let prefix = lang.t("capsule.translateTo");
    let target = raw_target
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            openless_core::language_catalog::native_language_name(s).unwrap_or_else(|| s.to_owned())
        });
    match target {
        Some(name) => SharedString::from(format!("{prefix} {name}")),
        None => prefix,
    }
}

fn clamp_badge_widths(
    viewport_w: f32,
    metrics: CapsuleMetrics,
    visible_count: usize,
) -> (f32, f32) {
    let gap = (6. * metrics.scale).round().max(4.);
    let row_max_w = (viewport_w - 16.)
        .max(120.)
        .min(metrics.badge_row_max_width);
    let item_max_w = if visible_count > 1 {
        let count = visible_count as f32;
        ((row_max_w - gap * (count - 1.)) / count)
            .max(72.)
            .min(metrics.badge_max_width)
    } else {
        row_max_w.min(metrics.badge_max_width)
    };
    (row_max_w, item_max_w)
}

#[derive(Clone, Default)]
struct BadgeCache {
    style_title: Option<SharedString>,
    translation_title: Option<SharedString>,
    ref_title: Option<SharedString>,
    smart_mic_title: Option<SharedString>,
    smart_mic_fallback: bool,
    rear_title: Option<SharedString>,
}

#[derive(Clone, Default)]
struct BadgeSnapshot {
    style_title: Option<SharedString>,
    translation_title: Option<SharedString>,
    ref_title: Option<SharedString>,
    smart_mic_title: Option<SharedString>,
    smart_mic_fallback: bool,
    notice: Option<SharedString>,
}

struct BadgeRenderState {
    container_leaving: bool,
    items: [(f32, f32, bool); 5],
}

fn smart_mic_title(status: &openless_core::SmartMicStatus, lang: Language) -> SharedString {
    use openless_core::SmartMicFallbackReason::*;
    if status.healthy_count == 0 {
        return lang.t("desktop.smartMicBadgeLost");
    }
    let device = status
        .active_device
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            lang.t("settings.recording.microphoneSystemDefault")
                .to_string()
        });
    let scope = match status.fallback_reason {
        None => status.healthy_count.to_string(),
        Some(SingleDevice) => lang.t("desktop.smartMicBadgeSingle").to_string(),
        Some(FallbackToDefault) => lang.t("desktop.smartMicBadgeFallback").to_string(),
        Some(reason) => {
            let label = lang.t(if reason == PartialOpenFailed {
                "desktop.smartMicBadgeUnavailable"
            } else {
                "desktop.smartMicBadgeDisconnected"
            });
            format!("{label} {}/{}", status.healthy_count, status.total_count)
        }
    };
    format!("{scope} · {device}").into()
}

impl BadgeCache {
    fn build(frame: &Frame, lang: Language, desktop: &Desktop) -> Self {
        let state = &frame.state;
        let style_title = state.skip_auto_style.then(|| {
            state
                .style_pack_name
                .as_deref()
                .map(|s| SharedString::from(s.to_owned()))
                .unwrap_or_else(|| lang.t("capsule.styleStatus"))
        });
        let translation_title = state
            .translation_active
            .then(|| translation_badge_title(lang, state.translation_target.as_deref()));
        let ref_title =
            (state.reference_count > 0 || state.reference_notice.is_some()).then(|| {
                let materials = lang.t("capsule.references");
                match state.reference_notice.as_deref() {
                    None => materials,
                    Some(notice) => {
                        let message = lang.t(if notice == "tooLarge" {
                            "capsule.referenceNotice.tooLarge"
                        } else {
                            "capsule.referenceNotice.captureFailed"
                        });
                        if state.reference_count > 0 {
                            format!("{materials} · {message}").into()
                        } else {
                            message
                        }
                    }
                }
            });
        let smart_mic =
            if state.phase == "recording" && !state.selection_polish && frame.interactive {
                desktop
                    .core
                    .latest_smart_mic_status()
                    .filter(|(id, _)| id.is_some_and(|id| id.to_string() == frame.session_id))
                    .map(|(_, status)| status)
            } else {
                None
            };
        let smart_mic_fallback = smart_mic
            .as_ref()
            .is_some_and(openless_core::SmartMicStatus::is_fallback);
        let smart_mic_title = smart_mic
            .as_ref()
            .map(|status| smart_mic_title(status, lang));
        let rear_title = (frame.processing_count > 0).then(|| {
            let text = if frame.processing_translation {
                lang.t("capsule.translating")
            } else {
                lang.t("capsule.transcribing")
            };
            if frame.processing_count > 1 {
                format!("{text} · {}", frame.processing_count).into()
            } else {
                text
            }
        });
        Self {
            style_title,
            translation_title,
            ref_title,
            smart_mic_title,
            smart_mic_fallback,
            rear_title,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SubmittedControls {
    stop: Option<SessionId>,
    // A foreground capture and a background job can both be cancelled.
    cancelled: [Option<SessionId>; 2],
}

impl SubmittedControls {
    fn can_send(self, id: SessionId, action: Action) -> bool {
        if self.cancelled.contains(&Some(id)) {
            return false;
        }
        !(action == Action::Confirm && self.stop == Some(id))
    }

    fn record(&mut self, id: SessionId, action: Action) {
        match action {
            Action::Confirm => self.stop = Some(id),
            Action::Cancel => self.cancelled = [Some(id), self.cancelled[0]],
        }
    }
}

#[derive(Default)]
struct ControlDispatch {
    sent: SubmittedControls,
    tail: Option<tokio::task::JoinHandle<()>>,
}

impl ControlDispatch {
    fn enqueue(
        &mut self,
        sender: &async_channel::Sender<crate::HostMessage>,
        mut message: crate::HostMessage,
    ) -> bool {
        if sender.is_closed() {
            return false;
        }
        if self.tail.as_ref().is_none_or(|task| task.is_finished()) {
            match sender.try_send(message) {
                Ok(()) => return true,
                Err(async_channel::TrySendError::Closed(_)) => return false,
                Err(async_channel::TrySendError::Full(pending)) => message = pending,
            }
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            log::warn!("Recording control retry skipped without a Tokio runtime");
            return false;
        };
        // Concurrent blocked sends can wake out of order. Link only accepted
        // Stop/Cancel clicks in this panel, including those arriving between
        // a slot becoming free and the previous task getting scheduled.
        let previous = self.tail.take();
        let sender = sender.clone();
        self.tail = Some(runtime.spawn(async move {
            if let Some(previous) = previous {
                let _ = previous.await;
            }
            if sender.send(message).await.is_err() {
                log::debug!("Recording control channel closed before delivery");
            }
        }));
        true
    }
}

fn submit_recording_control(
    frame: &Frame,
    key: &str,
    seq: u64,
    action: Action,
    dispatch: &mut ControlDispatch,
    sender: &async_channel::Sender<crate::HostMessage>,
) -> bool {
    if !frame.accepts(key, seq, action) {
        return false;
    }
    let Ok(id) = uuid::Uuid::parse_str(key) else {
        return false;
    };
    let id = SessionId::from_uuid(id);
    let message = crate::HostMessage::RecordingControl(id, action == Action::Cancel);
    if !dispatch.sent.can_send(id, action) || !dispatch.enqueue(sender, message) {
        return false;
    }
    dispatch.sent.record(id, action);
    true
}

fn control_interactive(
    frame: &Frame,
    session: Option<SessionId>,
    submitted: SubmittedControls,
    action: Action,
    alpha: f32,
) -> (bool, bool) {
    let stop_pending =
        action == Action::Confirm && session.is_some_and(|id| submitted.stop == Some(id));
    let active = session.is_some_and(|id| submitted.can_send(id, action))
        && frame.accepts(&frame.session_id, frame.sequence, action)
        && alpha > 0.15;
    (active, stop_pending)
}

fn recording_level(warming: bool, sequence: u64, now: f64, reduced: bool, meter: f32) -> f32 {
    if warming {
        0.
    } else if sequence == 0 {
        let t = if reduced { 0. } else { now as f32 };
        0.15 + 0.09 * (t * 6.).sin()
    } else {
        meter
    }
}

pub(super) fn warming_spinner_size(metrics: CapsuleMetrics, is_siri: bool) -> f32 {
    if is_siri {
        (14.0 * metrics.scale)
            .round()
            .clamp(11.0, metrics.siri_wave_height.min(22.0))
    } else {
        (13.0 * metrics.scale)
            .round()
            .clamp(10.0, metrics.classic_wave_height.min(20.0))
    }
}

fn warming_indicator(
    wave_w: f32,
    wave_h: f32,
    spinner_size: f32,
    color: Hsla,
    now: f64,
    reduced: bool,
) -> AnyElement {
    let turns = if reduced {
        0.
    } else {
        (now / 0.9).fract() as f32
    };
    row()
        .id("warming-indicator")
        .w(px(wave_w))
        .h(px(wave_h))
        .justify_center()
        .flex_shrink_0()
        .child(draw::spinner(turns, color, spinner_size))
        .into_any_element()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct RevealLifecycle {
    generation: u64,
    reveal_gen: Option<u64>,
    awaiting_reveal: bool,
}

impl RevealLifecycle {
    #[cfg(any(target_os = "macos", test))]
    fn arm(&mut self) {
        self.awaiting_reveal = true;
        self.reveal_gen = Some(self.generation);
    }

    #[cfg(any(target_os = "macos", test))]
    fn park(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.reveal_gen = None;
        self.awaiting_reveal = false;
    }

    #[cfg(all(target_os = "macos", feature = "perf-bench"))]
    fn suppress_reveal(&mut self) {
        self.reveal_gen = None;
        self.awaiting_reveal = false;
    }

    fn next_reused(&self) -> Self {
        let generation = self.generation.wrapping_add(1);
        Self {
            generation,
            reveal_gen: Some(generation),
            awaiting_reveal: true,
        }
    }

    fn next_session_switch(&self) -> Self {
        let generation = self.generation.wrapping_add(1);
        let pending = self.awaiting_reveal || self.reveal_gen.is_some();
        Self {
            generation,
            reveal_gen: pending.then_some(generation),
            awaiting_reveal: pending,
        }
    }

    #[cfg(any(target_os = "macos", test))]
    fn take_for_render(&mut self) -> Option<u64> {
        self.reveal_gen.take()
    }

    #[cfg(any(target_os = "macos", test))]
    fn complete_reveal(&mut self, reveal_generation: u64) -> bool {
        if self.generation == reveal_generation {
            self.awaiting_reveal = false;
            true
        } else {
            false
        }
    }
}

pub(crate) struct Panel {
    desktop: Arc<Desktop>,
    frame: Rc<Frame>,
    meter: Rc<Cell<f32>>,
    scheduled: bool,
    lang: Language,
    created: Instant,
    last: Instant,
    phase_at: Instant,
    started: Option<Instant>,
    slow_timer: Option<Task<()>>,
    label: Option<(bool, SharedString, f32)>,
    motion: super::transition::Transition,
    rail: super::rail::Rail,
    reduced: bool,
    regions: super::regions::Regions,
    picker: Option<picker::Options>,
    closing_picker: Option<picker::PickerSnapshot>,
    picker_notice: Option<SharedString>,
    picker_notice_task: Option<Task<()>>,
    picker_presence: Presence,
    style_picker_enabled: bool,
    satellite_presence: Presence,
    last_rear_title: Option<SharedString>,
    badge_presence: Presence,
    badge_item_presences: [Presence; 5],
    last_badges: BadgeSnapshot,
    rail_presence: Presence,
    badge_cache: BadgeCache,
    palette_cache: Option<(bool, Palette)>,
    lens: Vec<(SharedString, f32)>,
    style: CapsuleStyle,
    metrics: CapsuleMetrics,
    siri: siri::SiriState,
    dispatch: ControlDispatch,
    parked: bool,
    lifecycle: RevealLifecycle,
}

fn should_query_style_picker(frame: &Frame) -> bool {
    !frame.state.selection_polish
        && !frame.leaving
        && frame.state.phase == "recording"
        && !frame.state.warming
        && frame.state.skip_auto_style
}

#[cfg(target_os = "macos")]
fn blank_parked_frame() -> Frame {
    Frame {
        session_id: String::new(),
        sequence: 0,
        state: openless_capsule::CapsulePopupState {
            phase: "idle".into(),
            ..Default::default()
        },
        transcript: String::new(),
        show_transcript: false,
        transcript_hidden: true,
        transcript_font_size: 14.,
        transcript_style: openless_capsule::TranscriptStyle::Default,
        processing_count: 0,
        processing_translation: false,
        processing_session_id: None,
        theme: ThemeMode::System,
        leaving: true,
        interactive: false,
    }
}

pub(super) fn capsule_icon(name: &str, size_px: f32, color: Hsla) -> Svg {
    icon(name, size_px, color).size(px(size_px))
}

pub(super) fn processing(phase: &str) -> bool {
    matches!(phase, "transcribing" | "polishing" | "inserting")
}

fn pill_body_action(_phase: &str) -> Option<Action> {
    None
}
fn line(text: impl Into<SharedString>, font: f32, color: Hsla) -> Div {
    static TABULAR: std::sync::LazyLock<FontFeatures> =
        std::sync::LazyLock::new(|| FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])));
    let mut el = div()
        .flex()
        .whitespace_nowrap()
        .flex_shrink_0()
        .text_size(px(font))
        .text_color(color)
        .line_height(px(font * 1.32))
        .font_weight(FontWeight::MEDIUM)
        .child(text.into());
    el.text_style()
        .get_or_insert_with(Default::default)
        .font_features = Some(TABULAR.clone());
    el
}
fn measure(w: &Window, text: &str, font: f32) -> f32 {
    let mut style = w.text_style();
    style.font_weight = FontWeight::MEDIUM;
    let text = SharedString::from(text.replace(['\r', '\n'], " "));
    let run = style.to_run(text.len());
    f32::from(
        w.text_system()
            .shape_line(text, px(font), &[run], None)
            .width,
    )
}
pub(super) fn shadow(dark: bool) -> BoxShadow {
    BoxShadow {
        offset: point(px(0.), px(3.)),
        blur_radius: px(10.),
        spread_radius: px(0.),
        color: if dark {
            black().opacity(0.38)
        } else {
            rgba(0x0f172a2e).into()
        },
    }
}
impl Panel {
    pub fn new(
        desktop: Arc<Desktop>,
        frame: Rc<Frame>,
        lang: Language,
        meter: Rc<Cell<f32>>,
    ) -> Self {
        let now = Instant::now();
        let reduced = window_manager::reduced_motion();
        let mut motion = super::transition::Transition::default();
        let started = processing(&frame.state.phase).then(|| {
            let submitted = uuid::Uuid::parse_str(&frame.session_id)
                .ok()
                .and_then(|id| {
                    desktop
                        .core
                        .dictation_submitted_at(SessionId::from_uuid(id))
                })
                .unwrap_or(now);
            motion.sweep.update(
                0.,
                &frame.session_id,
                &frame.state.phase,
                frame.leaving,
                reduced,
            );
            submitted
        });
        let badge_cache = BadgeCache::build(&frame, lang, &desktop);
        let badge_item_presences = [
            Presence::settled(badge_cache.style_title.is_some()),
            Presence::settled(badge_cache.translation_title.is_some()),
            Presence::settled(badge_cache.ref_title.is_some()),
            Presence::settled(false),
            Presence::settled(badge_cache.smart_mic_title.is_some()),
        ];
        let last_badges = BadgeSnapshot {
            style_title: badge_cache.style_title.clone(),
            translation_title: badge_cache.translation_title.clone(),
            ref_title: badge_cache.ref_title.clone(),
            smart_mic_title: badge_cache.smart_mic_title.clone(),
            smart_mic_fallback: badge_cache.smart_mic_fallback,
            notice: None,
        };
        let last_rear_title = badge_cache.rear_title.clone();
        let regions = super::regions::Regions::default();
        if frame.interactive
            && frame.state.phase == "recording"
            && !frame.state.selection_polish
            && desktop.core.main_dictation_trace_enabled()
            && let Ok(id) = uuid::Uuid::parse_str(&frame.session_id)
        {
            regions.trace_first_controls(&desktop.core, SessionId::from_uuid(id));
        }
        Self {
            style_picker_enabled: should_query_style_picker(&frame)
                && desktop
                    .core
                    .dictation_picker_state()
                    .is_some_and(|s| s.enabled),
            desktop,
            meter,
            scheduled: false,
            lang,
            started,
            frame,
            created: started.unwrap_or(now),
            last: now,
            phase_at: now,
            slow_timer: None,
            label: None,
            motion,
            rail: Default::default(),
            reduced,
            regions,
            picker: None,
            closing_picker: None,
            picker_notice: None,
            picker_notice_task: None,
            picker_presence: Presence::settled(false),
            satellite_presence: Presence::default(),
            last_rear_title,
            badge_presence: Presence::default(),
            badge_item_presences,
            last_badges,
            rail_presence: Presence::default(),
            badge_cache,
            palette_cache: None,
            lens: Vec::new(),
            style: CapsuleStyle::Classic,
            metrics: CapsuleMetrics::default(),
            siri: siri::SiriState::default(),
            dispatch: ControlDispatch::default(),
            parked: false,
            lifecycle: RevealLifecycle::default(),
        }
    }
    #[cfg(all(target_os = "macos", feature = "perf-bench"))]
    pub(crate) fn measured_controls(&self, warming: bool) -> [[f32; 4]; 2] {
        let now = self.last.duration_since(self.created).as_secs_f64();
        let width = if self.style == CapsuleStyle::Siri {
            self.metrics.siri_recording_width
        } else {
            self.metrics.classic_recording_width
        };
        assert_eq!(self.frame.state.warming, warming);
        assert_eq!(self.motion.width.value(now), width);
        for tween in [
            &self.motion.opacity,
            &self.motion.layer,
            &self.motion.actions,
            &self.motion.entrance,
        ] {
            assert_eq!(tween.value(now), 1.);
        }
        self.regions.measured_controls(self.metrics.button_size)
    }
    #[cfg(target_os = "macos")]
    pub(super) fn arm_reveal(&mut self) {
        self.lifecycle.arm();
    }
    #[cfg(target_os = "macos")]
    pub(super) fn park(&mut self, w: &mut Window) {
        self.lifecycle.park();
        self.parked = true;
        self.scheduled = false;
        self.frame = Rc::new(blank_parked_frame());
        self.meter = Rc::new(Cell::new(0.));
        self.started = None;
        self.slow_timer = None;
        self.picker_notice_task = None;
        self.picker = None;
        self.closing_picker = None;
        self.picker_notice = None;
        self.picker_presence = Presence::settled(false);
        self.style_picker_enabled = false;
        self.satellite_presence = Presence::default();
        self.last_rear_title = None;
        self.badge_presence = Presence::default();
        self.badge_item_presences = [Presence::settled(false); 5];
        self.last_badges = BadgeSnapshot::default();
        self.badge_cache = BadgeCache::default();
        self.rail_presence = Presence::default();
        self.palette_cache = None;
        self.label = None;
        self.lens.clear();
        self.motion = super::transition::Transition::default();
        self.rail.reset();
        self.siri.reset();
        self.dispatch = ControlDispatch::default();
        self.regions = super::regions::Regions::default();
        window_manager::set_overlay_regions(w, &[]);
    }
    #[cfg(all(target_os = "macos", feature = "perf-bench"))]
    pub(crate) fn measure_reset(&mut self, window: &mut Window, frame: Rc<Frame>, meter: Rc<Cell<f32>>) {
        self.park(window);
        assert!(self.parked && self.frame.transcript.is_empty() && self.frame.state.text.is_empty());
        assert!(self.picker.is_none() && self.closing_picker.is_none() && self.last_rear_title.is_none());
        self.reset_for_reuse(self.desktop.clone(), frame, self.lang, meter);
        // The measurement window is hidden for its full lifetime.
        self.lifecycle.suppress_reveal();
    }

    #[cfg(target_os = "macos")]
    pub(super) fn reset_for_reuse(
        &mut self,
        desktop: Arc<Desktop>,
        frame: Rc<Frame>,
        lang: Language,
        meter: Rc<Cell<f32>>,
    ) {
        let next_lifecycle = self.lifecycle.next_reused();
        let mut next = Self::new(desktop, frame, lang, meter);
        next.lifecycle = next_lifecycle;
        *self = next;
    }
    pub(crate) fn set_style(&mut self, style: CapsuleStyle) {
        let style = super::normalize_style(style);
        if self.style != style {
            self.style = style;
            self.siri.reset();
            self.label = None;
        }
    }
    pub(crate) fn set_scale(&mut self, scale: f32) {
        let next = CapsuleMetrics::for_scale(scale);
        if self.metrics != next {
            self.metrics = next;
            self.label = None;
        }
    }
    pub(super) fn request_level(&mut self, cx: &mut Context<Self>) {
        if self.parked {
            return;
        }
        if !self.scheduled {
            self.scheduled = true;
            cx.notify()
        }
    }
    pub fn present(&mut self, frame: Rc<Frame>, lang: Language) {
        if self.parked {
            let next_lifecycle = self.lifecycle.next_reused();
            let mut next = Self::new(self.desktop.clone(), frame, lang, self.meter.clone());
            next.style = self.style;
            next.metrics = self.metrics;
            next.lifecycle = next_lifecycle;
            *self = next;
            return;
        }
        if self.frame.session_id != frame.session_id
            || self.frame.state.selection_polish != frame.state.selection_polish
        {
            let both_selection = self.frame.state.selection_polish && frame.state.selection_polish;
            let both_dictation =
                !self.frame.state.selection_polish && !frame.state.selection_polish;
            let next_lifecycle = self.lifecycle.next_session_switch();
            let mut next = Self::new(self.desktop.clone(), frame, lang, self.meter.clone());
            next.style = self.style;
            next.metrics = self.metrics;
            next.lifecycle = next_lifecycle;
            let now = self.created.elapsed().as_secs_f64();
            if both_dictation {
                if !super::transition::Transition::starts_with_controls(&next.frame) {
                    next.motion.handoff(&self.motion, now);
                    next.siri.handoff(&self.siri);
                }
                next.satellite_presence
                    .handoff(&self.satellite_presence, now);
                next.badge_presence.handoff(&self.badge_presence, now);
                for (dst, src) in next
                    .badge_item_presences
                    .iter_mut()
                    .zip(&self.badge_item_presences)
                {
                    dst.handoff(src, now);
                }
                next.rail_presence.handoff(&self.rail_presence, now);
                if next.last_badges.style_title.is_none() {
                    next.last_badges.style_title = self.last_badges.style_title.clone();
                }
                if next.last_badges.translation_title.is_none() {
                    next.last_badges.translation_title = self.last_badges.translation_title.clone();
                }
                if next.last_badges.ref_title.is_none() {
                    next.last_badges.ref_title = self.last_badges.ref_title.clone();
                }
                if next.last_badges.smart_mic_title.is_none() {
                    next.last_badges.smart_mic_title = self.last_badges.smart_mic_title.clone();
                    next.last_badges.smart_mic_fallback = self.last_badges.smart_mic_fallback;
                }
                if next.last_rear_title.is_none() {
                    next.last_rear_title = self.last_rear_title.clone();
                }
                if !self.reduced {
                    next.closing_picker = self
                        .picker
                        .as_ref()
                        .map(picker::Options::snapshot)
                        .or_else(|| self.closing_picker.clone());
                    next.picker_presence.handoff(&self.picker_presence, now);
                }
            } else if both_selection {
                next.motion.handoff_presence(&self.motion, now);
            }
            next.regions.reuse_masks(&self.regions);
            *self = next;
            return;
        }
        let now = Instant::now();
        if frame.state.phase != self.frame.state.phase {
            self.phase_at = now;
            self.stash_closing_picker();
            if processing(&frame.state.phase) && self.started.is_none() {
                self.started = Some(now);
            }
        }
        if !processing(&frame.state.phase) {
            self.slow_timer = None;
            if frame.state.phase == "recording" {
                self.started = None;
            }
        }
        if frame.leaving || !frame.interactive || frame.state.warming || !self.valid_picker(&frame)
        {
            self.stash_closing_picker();
        }
        if self.frame.state != frame.state || self.lang.code != lang.code {
            self.label = None;
        }
        self.style_picker_enabled = should_query_style_picker(&frame)
            && self
                .desktop
                .core
                .dictation_picker_state()
                .is_some_and(|s| s.enabled);
        self.lang = lang;
        self.badge_cache = BadgeCache::build(&frame, lang, &self.desktop);
        self.frame = frame;
    }
    fn dark(&self, w: &Window) -> bool {
        match self.frame.theme {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::System => matches!(
                w.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        }
    }
    fn session(&self) -> Option<SessionId> {
        uuid::Uuid::parse_str(&self.frame.session_id)
            .ok()
            .map(SessionId::from_uuid)
    }
    fn activate(
        &self,
        action: Action,
        rear: bool,
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let key = if rear {
            self.frame.processing_session_id.clone().unwrap_or_default()
        } else {
            self.frame.session_id.clone()
        };
        let seq = self.frame.sequence;
        cx.listener(move |s, _, _, cx| {
            cx.stop_propagation();
            if submit_recording_control(
                &s.frame,
                &key,
                seq,
                action,
                &mut s.dispatch,
                &s.desktop.messages,
            ) {
                cx.notify();
            }
        })
    }
    fn title(&self, slow: bool) -> String {
        let state = &self.frame.state;
        let l = self.lang;
        if state.text == "empty_transcript" {
            return l.t("capsule.emptyTranscript").to_string();
        }
        if slow && self.reduced {
            return l
                .t(if state.operating {
                    "capsule.using"
                } else {
                    "capsule.thinking"
                })
                .to_string();
        }
        if slow {
            return l.t("capsule.slowConnection").to_string();
        }
        if state.translation_active && processing(&state.phase) {
            return l.t("capsule.translating").to_string();
        }
        if !state.text.trim().is_empty() {
            return state.text.replace(['\r', '\n'], " ");
        }
        match state.phase.as_str() {
            "completed" => l.count("capsule.inserted", state.inserted_chars.unwrap_or_default()),
            "cancelled" => l.t("capsule.cancelled"),
            "error" => l.t("capsule.error"),
            _ if state.operating => l.t("capsule.using"),
            _ => l.t("capsule.thinking"),
        }
        .to_string()
    }
    fn control(
        &self,
        action: Action,
        p: Palette,
        colors: CapsuleColors,
        alpha: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let confirm = action == Action::Confirm;
        let (face, hover, pressed) = if self.style == CapsuleStyle::Siri {
            let (face, hover) = siri::control_face(confirm, p.dark, self.metrics);
            (face, hover, siri::control_active_bg(confirm, p.dark))
        } else {
            let (face, hover) = control_face(action, p, self.metrics);
            let pressed = if confirm {
                colors.control_confirm_active
            } else {
                colors.control_cancel_active
            };
            (face, hover, pressed)
        };
        let (active, stop_pending) = control_interactive(
            &self.frame,
            self.session(),
            self.dispatch.sent,
            action,
            alpha,
        );
        let visual_alpha = if stop_pending { alpha * 0.55 } else { alpha };
        face.opacity(visual_alpha).when(active, |d| {
            self.regions
                .mark_control(d)
                .cursor_pointer()
                .hover(move |d| d.bg(hover))
                .active(move |d| d.bg(pressed))
                .on_click(self.activate(action, false, cx))
        })
    }

    fn selection_notice_text(&self) -> SharedString {
        let state = &self.frame.state;
        let phase = state.phase.as_str();
        let running = processing(phase);
        let completed = phase == "completed";
        let cancelled = phase == "cancelled";
        if !state.text.trim().is_empty() {
            state.text.replace(['\r', '\n'], " ").into()
        } else if running {
            self.lang.t("capsule.selectionPolish.polishing")
        } else if completed {
            self.lang.t("capsule.selectionPolish.replaced")
        } else if cancelled {
            self.lang.t("capsule.selectionPolish.noSelection")
        } else {
            self.lang.t("capsule.selectionPolish.failed")
        }
    }

    fn selection_notice(
        &self,
        now: f64,
        colors: CapsuleColors,
        width: f32,
        viewport_w: f32,
    ) -> Stateful<Div> {
        let state = &self.frame.state;
        let dark = colors.dark;
        let phase = state.phase.as_str();
        let running = processing(phase);
        let failed = phase == "error";
        let completed = phase == "completed";
        let cancelled = phase == "cancelled";
        let text = self.selection_notice_text();
        let accent: Hsla = if failed {
            rgb(if dark { 0xff8278 } else { 0xdc2626 }).into()
        } else if completed {
            rgb(if dark { 0x63d596 } else { 0x16a34a }).into()
        } else if cancelled {
            rgb(if dark { 0xf4f7fb } else { 0x18181b }).into()
        } else {
            rgb(if dark { 0x8fc0ff } else { 0x2563eb }).into()
        };
        let bg = colors.notice_bg;
        let border = if failed {
            colors.notice_error_border
        } else {
            colors.notice_border
        };
        let m = self.metrics;
        let max_w = m.selection_max_width.min((viewport_w - 16.).max(120.));
        let indicator = row()
            .size(px(m.selection_icon))
            .justify_center()
            .flex_shrink_0()
            .child(if running {
                let turns = if self.reduced {
                    0.
                } else {
                    (now / 0.75).fract() as f32
                };
                draw::spinner(turns, accent, m.selection_icon).into_any_element()
            } else if completed {
                capsule_icon("check", m.selection_icon, accent).into_any_element()
            } else if failed {
                capsule_icon("alert", m.selection_icon, accent).into_any_element()
            } else {
                div()
                    .size(px((6. * m.scale).round().max(5.)))
                    .rounded_full()
                    .bg(accent)
                    .into_any_element()
            });
        row()
            .id("selection-notice")
            .w(px(width))
            .h(px(m.selection_height))
            .max_w(px(max_w))
            .px(px(m.selection_pad_x))
            .gap(px(m.selection_gap))
            .rounded_full()
            .border_1()
            .border_color(border)
            .bg(bg)
            .shadow(vec![shadow(dark)])
            .overflow_hidden()
            .child(indicator)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(m.selection_font))
                    .line_height(px(m.selection_line_height))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(accent)
                    .child(text),
            )
    }

    fn pill(
        &self,
        p: Palette,
        colors: CapsuleColors,
        now: f64,
        heights: [f32; 11],
        siri_sample: Option<siri::SiriSample>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let state = &self.frame.state;
        let running = processing(&state.phase);
        let is_siri = siri_sample.is_some();
        let mood = siri::SiriMood::from_phase(&state.phase);
        let ink = if is_siri {
            siri::text_ink(mood, p.dark)
        } else if state.phase == "error" {
            if p.dark { p.red } else { rgb(0xc92d36).into() }
        } else {
            wave_ink(p)
        };
        let m = self.metrics;
        let width = self.motion.width.value(now);
        let layer = self.motion.layer.value(now);
        let entrance = self.motion.entrance.value(now);
        let shift = motion::config().toolbar_slide_px * m.scale * (1. - entrance);
        let controls = self.motion.actions.value(now)
            * layer
            * (motion::TOOLBAR_BUTTON_OPACITY_FROM
                + (1. - motion::TOOLBAR_BUTTON_OPACITY_FROM) * entrance);
        let status = self.motion.status.value(now);
        let sweep_sample = self.motion.sweep.sample(now);
        let warming = state.warming;

        let inner_content = if let Some(sample) = siri_sample {
            let mut inner = div()
                .id("siri-inner")
                .relative()
                .size_full()
                .flex()
                .items_center()
                .justify_center();
            if let Some((progress, alpha)) = sweep_sample {
                inner = inner.child(siri::progress_ribbon(
                    progress,
                    sample.hue_shift,
                    alpha,
                    p.dark,
                ));
            }
            if layer > 0. {
                let center = if warming {
                    warming_indicator(
                        m.siri_wave_width,
                        m.siri_wave_height,
                        warming_spinner_size(m, true),
                        siri::spectrum_at(sample.hue_shift, mood, p.dark),
                        now,
                        self.reduced,
                    )
                } else {
                    siri::waveform(sample, p.dark, m).into_any_element()
                };
                inner = inner.child(div().opacity(layer).child(center));
            }
            if controls > 0. {
                let left_inset = m.siri_control_inset(shift);
                let right_inset = m.siri_control_inset(-shift);
                inner = inner
                    .child(
                        row()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(left_inset))
                            .child(self.control(Action::Cancel, p, colors, controls, cx)),
                    )
                    .child(
                        row()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .right(px(right_inset))
                            .child(self.control(Action::Confirm, p, colors, controls, cx)),
                    );
            }
            if status > 0. && running {
                let orb_left = (m.siri_orb_left - m.siri_rim - m.siri_inner_border).max(2.);
                inner = inner.child(
                    row()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(orb_left))
                        .opacity(status)
                        .child(siri::orb(sample, p.dark, m)),
                );
            }
            if status > 0.
                && let Some((slow, title, advance)) = &self.label
            {
                let chrome_inset = m.siri_rim + m.siri_inner_border;
                let (left_px, inset_total) = if running {
                    (
                        (m.siri_status_left_with_orb - chrome_inset).max(4.),
                        m.siri_status_inset_with_orb,
                    )
                } else {
                    ((m.status_pad_x - chrome_inset).max(4.), m.siri_status_inset)
                };
                let area = (width - inset_total).max(1.);
                let mut message = row()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w(px(area))
                    .left(px(left_px))
                    .justify_center()
                    .overflow_hidden()
                    .opacity(status);
                if (*advance > area || *slow) && !self.reduced {
                    let gap = m.status_marquee_gap;
                    let offset = if *slow {
                        let elapsed = self
                            .started
                            .map_or(0., |start| start.elapsed().as_secs_f32());
                        ((elapsed - 4.2).max(0.) / 5.4).fract() * (advance + gap)
                    } else {
                        ((self.phase_at.elapsed().as_secs_f32() - 0.55).max(0.) * 34.)
                            % (advance + gap)
                    };
                    message = message.child(
                        row()
                            .absolute()
                            .left(px(-offset))
                            .gap(px(gap))
                            .flex_shrink_0()
                            .child(line(title.clone(), m.status_font, ink))
                            .child(line(title.clone(), m.status_font, ink)),
                    );
                } else if running && !self.lens.is_empty() && !self.reduced {
                    let elapsed = self
                        .started
                        .map_or(0., |start| start.elapsed().as_secs_f32());
                    let peak = siri::spectrum_at(sample.hue_shift + 0.32, mood, p.dark);
                    message = message.children(self.lens.iter().map(|(text, delay)| {
                        let t = ((elapsed - delay) / 0.68).clamp(0., 1.);
                        let ease = openless_capsule::motion::EASE_IN_OUT;
                        let rise = ease.at(t / 0.32);
                        let fall = ease.at((t - 0.32) / 0.68);
                        let scale = 1. + 0.22 * rise - 0.16 * fall;
                        let color = ink.blend(peak.opacity(rise - fall));
                        motion::project(
                            line(text.clone(), m.status_font, color),
                            scale,
                            Point::default(),
                            0.78 + 0.22 * rise,
                            false,
                        )
                    }));
                } else {
                    message = message.child(
                        p.tabular(
                            div()
                                .max_w_full()
                                .text_ellipsis()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_color(ink)
                                .text_size(px(m.status_font))
                                .line_height(px(m.status_line_height))
                                .font_weight(FontWeight::MEDIUM)
                                .child(title.clone()),
                        ),
                    );
                }
                inner = inner.child(message);
            }
            Some(inner)
        } else {
            None
        };

        let mut pill = if let (Some(sample), Some(inner)) = (siri_sample, inner_content) {
            siri::pill_surface(width, sample, mood, p.dark, m, inner)
        } else {
            pill_surface(width, p, m)
        };
        if !is_siri {
            if let Some((value, alpha)) = sweep_sample {
                pill = pill.child(draw::sweep(value, now as f32, alpha, p.dark));
            }
            if layer > 0. {
                let center = if warming {
                    warming_indicator(
                        m.classic_wave_width,
                        m.classic_wave_height,
                        warming_spinner_size(m, false),
                        colors.secondary,
                        now,
                        self.reduced,
                    )
                } else {
                    draw::waveform(heights, ink, m).into_any_element()
                };
                pill = pill.child(div().opacity(layer).child(center));
            }
            if controls > 0. {
                let left_inset = m.classic_control_inset(width, shift);
                let right_inset = m.classic_control_inset(width, -shift);
                pill = pill
                    .child(
                        row()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(left_inset))
                            .child(self.control(Action::Cancel, p, colors, controls, cx)),
                    )
                    .child(
                        row()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .right(px(right_inset))
                            .child(self.control(Action::Confirm, p, colors, controls, cx)),
                    );
            }
            if status > 0.
                && let Some((slow, title, advance)) = &self.label
            {
                let area = (width - m.siri_status_inset).max(1.);
                let left_px = (m.status_pad_x - m.classic_border).max(4.);
                let mut message = row()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w(px(area))
                    .left(px(left_px))
                    .justify_center()
                    .overflow_hidden()
                    .opacity(status);
                if (*advance > area || *slow) && !self.reduced {
                    let gap = m.status_marquee_gap;
                    let offset = if *slow {
                        let elapsed = self
                            .started
                            .map_or(0., |start| start.elapsed().as_secs_f32());
                        ((elapsed - 4.2).max(0.) / 5.4).fract() * (advance + gap)
                    } else {
                        ((self.phase_at.elapsed().as_secs_f32() - 0.55).max(0.) * 34.)
                            % (advance + gap)
                    };
                    message = message.child(
                        row()
                            .absolute()
                            .left(px(-offset))
                            .gap(px(gap))
                            .flex_shrink_0()
                            .child(line(title.clone(), m.status_font, ink))
                            .child(line(title.clone(), m.status_font, ink)),
                    );
                } else if running && !self.lens.is_empty() && !self.reduced {
                    let elapsed = self
                        .started
                        .map_or(0., |start| start.elapsed().as_secs_f32());
                    let peak = Hsla::from(rgb(if p.dark { 0x93c5fd } else { 0x2563eb }));
                    message = message.children(self.lens.iter().map(|(text, delay)| {
                        let t = ((elapsed - delay) / 0.68).clamp(0., 1.);
                        let ease = openless_capsule::motion::EASE_IN_OUT;
                        let rise = ease.at(t / 0.32);
                        let fall = ease.at((t - 0.32) / 0.68);
                        let scale = 1. + 0.22 * rise - 0.16 * fall;
                        let color = ink.blend(peak.opacity(rise - fall));
                        motion::project(
                            line(text.clone(), m.status_font, color),
                            scale,
                            Point::default(),
                            0.78 + 0.22 * rise,
                            false,
                        )
                    }));
                } else {
                    message = message.child(
                        p.tabular(
                            div()
                                .max_w_full()
                                .text_ellipsis()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_color(ink)
                                .text_size(px(m.status_font))
                                .line_height(px(m.status_line_height))
                                .font_weight(FontWeight::MEDIUM)
                                .child(title.clone()),
                        ),
                    );
                }
                pill = pill.child(message);
            }
        }
        // Keep processing pills passive so accidental clicks never discard in-flight dictation;
        // cancellation stays explicit via Esc or visible cancel buttons.
        if let Some(action) = pill_body_action(&state.phase) {
            pill = self
                .regions
                .mark(pill)
                .cursor_pointer()
                .on_click(self.activate(action, false, cx));
        }
        pill
    }

    fn badges(
        &self,
        colors: CapsuleColors,
        offset: f32,
        viewport_w: f32,
        state: BadgeRenderState,
        cx: &Context<Self>,
    ) -> Div {
        let frame_state = &self.frame.state;
        let snapshot = &self.last_badges;
        let container_leaving = state.container_leaving;
        let item_states = state.items;
        let m = self.metrics;
        let visible_count = usize::from(snapshot.style_title.is_some() && item_states[0].0 > 0.001)
            + usize::from(snapshot.translation_title.is_some() && item_states[1].0 > 0.001)
            + usize::from(snapshot.ref_title.is_some() && item_states[2].0 > 0.001)
            + usize::from(snapshot.smart_mic_title.is_some() && item_states[4].0 > 0.001)
            + usize::from(snapshot.notice.is_some() && item_states[3].0 > 0.001);
        let (row_max_w, item_max_w) = clamp_badge_widths(viewport_w, m, visible_count.max(1));
        let mut row = row()
            .absolute()
            .bottom(px(offset))
            .gap(px((6. * m.scale).round().max(4.)))
            .justify_center()
            .max_w(px(row_max_w));
        let badge = |id: &'static str, bg: Hsla, border: Hsla| {
            crate::widgets::row()
                .id(id)
                .gap(px(m.badge_gap))
                .px(px(m.badge_pad_x))
                .h(px(m.badge_height))
                .rounded_full()
                .bg(bg)
                .border_1()
                .border_color(border)
                .shadow(vec![shadow(colors.dark)])
        };
        let project_item = |el: Stateful<Div>, op: f32, progress: f32| {
            let hidden = 1. - progress;
            motion::project(
                el,
                0.94 + 0.06 * progress,
                point(px(0.), px(2. * hidden)),
                op,
                true,
            )
        };
        for (idx, picker, id, title) in [
            (0usize, Picker::Style, "style", snapshot.style_title.clone()),
            (
                1usize,
                Picker::Language,
                "translation",
                snapshot.translation_title.clone(),
            ),
        ] {
            let (item_op, item_progress, item_leaving) = item_states[idx];
            if let Some(title) = title
                && item_op > 0.001
            {
                let supports_picker = self.frame.interactive
                    && !self.frame.leaving
                    && frame_state.phase == "recording"
                    && (picker != Picker::Style || self.style_picker_enabled);
                let is_open =
                    self.active_picker() == Some(picker) && !container_leaving && !item_leaving;
                let enabled = supports_picker
                    && !frame_state.warming
                    && !container_leaving
                    && !item_leaving
                    && item_op > 0.05;
                let bg = if is_open {
                    colors.badge_open
                } else {
                    colors.badge_bg
                };
                let border = if is_open {
                    colors.badge_open_border
                } else {
                    colors.badge_border
                };
                let el = badge(id, bg, border)
                    .max_w(px(item_max_w))
                    .overflow_hidden()
                    .child(
                        line(title, m.status_font, colors.accent_text)
                            .flex_shrink()
                            .min_w_0()
                            .truncate(),
                    )
                    .when(supports_picker, |d| {
                        let chev = capsule_icon(
                            "chevDown",
                            m.badge_chev,
                            colors.accent_text.opacity(if enabled { 1. } else { 0. }),
                        );
                        let chev = if is_open {
                            chev.with_transformation(Transformation::rotate(percentage(0.5)))
                        } else {
                            chev
                        };
                        d.child(
                            crate::widgets::row()
                                .size(px(m.badge_chev))
                                .justify_center()
                                .flex_shrink_0()
                                .child(chev),
                        )
                    })
                    .when(enabled, |d| {
                        self.regions
                            .mark(d)
                            .cursor_pointer()
                            .hover(move |d| d.bg(colors.badge_hover))
                            .active(move |d| d.bg(colors.badge_active))
                            .on_click(cx.listener(move |s, _, _, cx| s.toggle_picker(picker, cx)))
                    });
                row = row.child(project_item(el, item_op, item_progress));
            }
        }
        let (mic_op, mic_progress, _) = item_states[4];
        if let Some(title) = snapshot.smart_mic_title.clone()
            && mic_op > 0.001
        {
            let fallback = snapshot.smart_mic_fallback;
            let tint = if fallback {
                Hsla::from(rgb(if colors.dark { 0xf59e0b } else { 0xb45309 }))
            } else {
                colors.text
            };
            let el = badge("smart-mic", colors.badge_bg, colors.badge_border)
                .max_w(px(item_max_w.min(195. * m.scale)))
                .overflow_hidden()
                .when(fallback, |d| d.border_color(tint.opacity(0.45)))
                .child(capsule_icon("mic", m.badge_icon, tint))
                .child(
                    line(title, m.status_font, tint)
                        .flex_shrink()
                        .min_w_0()
                        .truncate(),
                );
            row = row.child(project_item(el, mic_op, mic_progress));
        }
        let (ref_op, ref_progress, _) = item_states[2];
        if let Some(title) = snapshot.ref_title.clone()
            && ref_op > 0.001
        {
            let el = badge("refs", colors.badge_bg, colors.badge_border)
                .max_w(px(item_max_w))
                .overflow_hidden()
                .child(capsule_icon("paperclip", m.badge_icon, colors.text))
                .child(
                    line(title, m.status_font, colors.text)
                        .flex_shrink()
                        .min_w_0()
                        .truncate(),
                );
            row = row.child(project_item(el, ref_op, ref_progress));
        }
        let (err_op, err_progress, _) = item_states[3];
        if let Some(err) = snapshot.notice.clone()
            && err_op > 0.001
        {
            let el = badge(
                "picker-error",
                colors.badge_error_bg,
                colors.badge_error_border,
            )
            .max_w(px(row_max_w.min(m.badge_error_max_width)))
            .overflow_hidden()
            .child(capsule_icon("alert", m.badge_icon, colors.red))
            .child(
                line(err, m.status_font, colors.red)
                    .flex_shrink()
                    .min_w_0()
                    .truncate(),
            );
            row = row.child(project_item(el, err_op, err_progress));
        }
        row
    }
}

impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.parked {
            self.scheduled = false;
            return div();
        }
        #[cfg(target_os = "macos")]
        if let Some(reveal_generation) = self.lifecycle.take_for_render() {
            let weak = cx.weak_entity();
            w.on_next_frame(move |window, cx| {
                let _ = weak.update(cx, |panel, _| {
                    if !panel.parked && panel.lifecycle.complete_reveal(reveal_generation) {
                        window_manager::reveal_overlay(window);
                    }
                });
            });
        }
        let m = self.metrics;
        let viewport = w.viewport_size();
        let viewport_w = f32::from(viewport.width);
        w.set_rem_size(px(m.rem_size));
        self.reduced = window_manager::reduced_motion();
        let instant = Instant::now();
        let now = instant.duration_since(self.created).as_secs_f64();
        let dt = instant.duration_since(self.last).as_secs_f32();
        self.last = instant;
        let cfg = motion::config();
        let open_secs = f64::from(cfg.scale_ms(POPOVER_OPEN_MS)) * 0.001;
        let exit_secs = f64::from(cfg.scale_ms(POPOVER_EXIT_MS)) * 0.001;
        let recording = self.frame.state.phase == "recording";
        let running = processing(&self.frame.state.phase);
        let warming = self.frame.state.warming;
        let leaving = self.frame.leaving;
        let interactive = self.frame.interactive;
        let selection_polish = self.frame.state.selection_polish;
        if selection_polish {
            let dark = self.dark(w);
            let colors = CapsuleColors::for_theme(dark);
            let notice_text = self.selection_notice_text();
            let text_w = measure(w, notice_text.as_ref(), m.selection_font);
            let target_w = m.selection_notice_width(text_w);
            let motion = self
                .motion
                .update(&self.frame, now, target_w, None, self.reduced);
            self.rail.reset();
            self.scheduled = motion || (running && !self.reduced);
            if self.scheduled {
                w.request_animation_frame();
            }
            let hidden = 1. - self.motion.presence.value(now);
            let scale = 1. - 0.04 * hidden;
            let offset = point(px(0.), px(-3. * hidden));
            let opacity = self.motion.opacity.value(now);
            let notice_w = self.motion.width.value(now);
            let stage = col()
                .relative()
                .size_full()
                .items_center()
                .justify_end()
                .pb(px(m.stage_bottom_pad))
                .child(motion::project(
                    self.selection_notice(now, colors, notice_w, viewport_w),
                    scale,
                    offset,
                    opacity,
                    true,
                ));
            return self.regions.apply(stage);
        }
        let processing_time = self
            .started
            .map_or(0., |start| instant.duration_since(start).as_secs_f32());
        let slow = running && processing_time >= 4.2;
        if self.reduced && running && !slow && self.slow_timer.is_none() {
            self.slow_timer = Some(cx.spawn(async move |view, cx| {
                Timer::after(Duration::from_secs_f32((4.21 - processing_time).max(0.))).await;
                let _ = view.update(cx, |s, cx| {
                    s.slow_timer = None;
                    cx.notify()
                });
            }));
        }
        let dark = self.dark(w);
        let colors = CapsuleColors::for_theme(dark);
        let p = match self.palette_cache {
            Some((d, pal)) if d == dark => pal,
            _ => {
                let pal = Palette::new(dark);
                self.palette_cache = Some((dark, pal));
                pal
            }
        };
        let is_siri = self.style == CapsuleStyle::Siri;
        let base_width = if is_siri {
            m.siri_recording_width
        } else {
            m.classic_recording_width
        };
        let status_inset = if is_siri && running {
            m.siri_status_inset_with_orb
        } else {
            m.siri_status_inset
        };
        let max_lens_advance = base_width - status_inset;
        if !recording
            && self
                .label
                .as_ref()
                .is_none_or(|(was_slow, _, _)| *was_slow != slow)
        {
            let title = self.title(slow);
            let advance = measure(w, &title, m.status_font);
            self.lens.clear();
            if running && !slow && !self.reduced && advance <= max_lens_advance {
                let n = title.graphemes(true).count().saturating_sub(1).max(1) as f32;
                self.lens
                    .extend(title.graphemes(true).enumerate().map(|(i, ch)| {
                        let delay = (40. + (i as f32 / n).powf(1.55) * 960.).round() * 0.001;
                        (
                            SharedString::from(if ch == " " { "\u{a0}" } else { ch }.to_owned()),
                            delay,
                        )
                    }));
            }
            self.label = Some((slow, title.into(), advance));
        }
        let target = if leaving {
            if is_siri {
                m.siri_leaving_width
            } else {
                m.classic_leaving_width
            }
        } else if let Some((_, _, advance)) = &self.label
            && self.frame.state.phase == "error"
        {
            m.error_pill_width(
                is_siri,
                *advance,
                self.frame.state.text == "empty_transcript",
            )
        } else {
            base_width
        };
        let level = recording_level(
            warming,
            self.frame.sequence,
            now,
            self.reduced,
            self.meter.get(),
        );
        let aurora = self.frame.transcript_style == openless_capsule::TranscriptStyle::Aurora;
        let has_text = self.frame.show_transcript
            && !self.frame.transcript_hidden
            && !self.frame.transcript.is_empty();
        let caption_font = (self.frame.transcript_font_size * m.scale).clamp(11., 28.);
        let caption = if aurora {
            let present = super::rail::aurora_band_present(
                self.frame.show_transcript,
                self.frame.transcript_hidden,
                selection_polish,
                leaving,
                &self.frame.state.phase,
                warming,
            );
            let settled = matches!(
                self.frame.state.phase.as_str(),
                "transcribing" | "polishing"
            );
            self.rail.update_aurora(
                w,
                present,
                settled,
                &self.frame.transcript,
                caption_font,
                now,
                dt,
                self.reduced,
            )
        } else if has_text {
            self.rail.update(
                w,
                &self.frame.transcript,
                caption_font,
                now,
                dt,
                self.reduced,
            )
        } else if !self.rail_presence.is_visible(now) {
            self.rail.reset();
            false
        } else {
            false
        };
        let has_badge = self.frame.state.translation_active
            || self.frame.state.skip_auto_style
            || self.frame.state.reference_count > 0
            || self.frame.state.reference_notice.is_some()
            || self.badge_cache.smart_mic_title.is_some()
            || self.picker_notice.is_some();
        let badge_y = if aurora {
            if self.rail.aurora_visible(now) {
                m.badge_y_aurora
            } else {
                m.badge_y_base
            }
        } else if has_text {
            m.badge_y_rail
        } else {
            m.badge_y_base
        };
        let motion = self.motion.update(
            &self.frame,
            now,
            target,
            has_badge.then_some(badge_y),
            self.reduced,
        );
        if leaving && self.picker.is_some() {
            self.stash_closing_picker();
        }
        let want_rear = self.badge_cache.rear_title.is_some() && (recording || running) && !leaving;
        if want_rear {
            self.last_rear_title = self.badge_cache.rear_title.clone();
        }
        let satellite_anim =
            self.satellite_presence
                .update(now, want_rear, open_secs, exit_secs, 0., self.reduced);
        if !self.satellite_presence.is_visible(now) {
            self.last_rear_title = None;
        }
        let want_rail = !aurora && has_text && !leaving;
        let rail_anim =
            self.rail_presence
                .update(now, want_rail, open_secs, exit_secs, 0., self.reduced);
        if !aurora && !self.rail_presence.is_visible(now) {
            self.rail.reset();
        }
        let want_badges = has_badge && !leaving;
        let was_container_hidden = !self.badge_presence.is_visible(now);
        let badge_anim =
            self.badge_presence
                .update(now, want_badges, open_secs, exit_secs, 0., self.reduced);
        let item_wants = [
            self.badge_cache.style_title.is_some(),
            self.badge_cache.translation_title.is_some(),
            self.badge_cache.ref_title.is_some(),
            self.picker_notice.is_some(),
            self.badge_cache.smart_mic_title.is_some(),
        ];
        let mut items_anim = false;
        if want_badges {
            if item_wants[0] {
                self.last_badges.style_title = self.badge_cache.style_title.clone();
            }
            if item_wants[1] {
                self.last_badges.translation_title = self.badge_cache.translation_title.clone();
            }
            if item_wants[2] {
                self.last_badges.ref_title = self.badge_cache.ref_title.clone();
            }
            if item_wants[3] {
                self.last_badges.notice = self.picker_notice.clone();
            }
            if item_wants[4] {
                self.last_badges.smart_mic_title = self.badge_cache.smart_mic_title.clone();
                self.last_badges.smart_mic_fallback = self.badge_cache.smart_mic_fallback;
            }
            if was_container_hidden {
                for (slot, want) in self.badge_item_presences.iter_mut().zip(item_wants) {
                    slot.jump(want);
                }
            } else {
                for (slot, want) in self.badge_item_presences.iter_mut().zip(item_wants) {
                    items_anim |= slot.update(now, want, open_secs, exit_secs, 0., self.reduced);
                }
            }
            if !self.badge_item_presences[0].is_visible(now) {
                self.last_badges.style_title = None;
            }
            if !self.badge_item_presences[1].is_visible(now) {
                self.last_badges.translation_title = None;
            }
            if !self.badge_item_presences[2].is_visible(now) {
                self.last_badges.ref_title = None;
            }
            if !self.badge_item_presences[3].is_visible(now) {
                self.last_badges.notice = None;
            }
            if !self.badge_item_presences[4].is_visible(now) {
                self.last_badges.smart_mic_title = None;
            }
        } else if !self.badge_presence.is_visible(now) {
            self.last_badges = BadgeSnapshot::default();
            for (slot, want) in self.badge_item_presences.iter_mut().zip(item_wants) {
                slot.jump(want);
            }
        }
        let want_picker = self.picker.is_some() && interactive && recording && !leaving && !warming;
        let picker_anim =
            self.picker_presence
                .update(now, want_picker, open_secs, exit_secs, 0., self.reduced);
        if want_picker || !self.picker_presence.is_visible(now) {
            self.closing_picker = None;
        }
        let siri_sample = is_siri.then(|| {
            self.siri.step(
                now,
                level,
                recording && !leaving,
                warming,
                running && !leaving,
                self.reduced,
            )
        });
        let heights = if is_siri {
            [0.; 11]
        } else {
            self.motion.waveform.heights(
                now,
                level,
                recording && !warming && !leaving,
                self.reduced,
            )
        };
        let marquee = self
            .label
            .as_ref()
            .is_some_and(|(slow, _, advance)| *slow || *advance > target - status_inset);
        self.scheduled = motion
            || caption
            || satellite_anim
            || rail_anim
            || badge_anim
            || items_anim
            || picker_anim
            || siri_sample.is_some_and(|s| s.animating)
            || (!self.reduced
                && (marquee
                    || recording
                        && (warming
                            || (!is_siri && self.motion.waveform.settling())
                            || self.frame.sequence == 0)));
        if self.scheduled {
            w.request_animation_frame()
        }
        let hidden = 1. - self.motion.presence.value(now);
        let scale = 1. - 0.04 * hidden;
        let offset = point(px(0.), px(-3. * hidden));
        let opacity = self.motion.opacity.value(now);
        let mut stage = col()
            .relative()
            .size_full()
            .items_center()
            .justify_end()
            .pb(px(m.stage_bottom_pad));
        if self.satellite_presence.is_visible(now)
            && let Some(text) = self.last_rear_title.clone()
        {
            let rear_op = self.satellite_presence.opacity(now);
            let rear_prog = self.satellite_presence.progress(now);
            let rear = row()
                .id("rear")
                .absolute()
                .bottom(px(m.rear_bottom))
                .min_w(px(m.rear_min_width))
                .max_w(px(m.rear_max_width.min((viewport_w - 16.).max(60.))))
                .overflow_hidden()
                .justify_center()
                .px(px(m.badge_pad_x))
                .h(px(m.rear_height))
                .pb(px((3. * m.scale).round().max(2.)))
                .rounded_full()
                .bg(colors.rear_bg)
                .border_1()
                .border_color(colors.rear_border)
                .child(
                    line(text, m.rear_font, colors.secondary)
                        .flex_shrink()
                        .min_w_0()
                        .truncate(),
                );
            let rear = if let Some(action) = pill_body_action(&self.frame.state.phase)
                && interactive
                && !leaving
                && self.satellite_presence.accepts_input(now)
            {
                self.regions
                    .mark(rear)
                    .cursor_pointer()
                    .on_click(self.activate(action, true, cx))
            } else {
                rear
            };
            stage = stage.child(motion::project(
                rear,
                0.96 + 0.04 * rear_prog,
                point(px(0.), px(8. * (1. - rear_prog))),
                rear_op,
                true,
            ));
        }
        if aurora {
            stage = stage.children(self.rail.render_aurora(w, p, now, self.reduced, m));
        }
        stage = stage.child(motion::project(
            self.pill(p, colors, now, heights, siri_sample, cx),
            scale,
            offset,
            opacity,
            true,
        ));
        if !aurora && self.rail_presence.is_visible(now) {
            let rl_op = self.rail_presence.opacity(now);
            let rl_prog = self.rail_presence.progress(now);
            stage = stage.child(motion::project(
                self.rail.render(w, p, now, self.reduced, m),
                0.96 + 0.04 * rl_prog,
                point(px(0.), px(-3. * (1. - rl_prog))),
                rl_op,
                true,
            ));
        }
        if self.badge_presence.is_visible(now) {
            let b_op = self.badge_presence.opacity(now);
            let b_prog = self.badge_presence.progress(now);
            let item_states = std::array::from_fn(|i| {
                let s = &self.badge_item_presences[i];
                (s.opacity(now), s.progress(now), s.is_leaving())
            });
            let badges = self.badges(
                colors,
                self.motion.badge_bottom.value(now),
                viewport_w,
                BadgeRenderState {
                    container_leaving: self.badge_presence.is_leaving() || leaving,
                    items: item_states,
                },
                cx,
            );
            stage = stage.child(motion::project(
                badges,
                0.96 + 0.04 * b_prog,
                point(px(0.), px(-3. * (1. - b_prog))),
                b_op,
                true,
            ));
        }
        if self.picker_presence.is_visible(now) {
            let pk_op = self.picker_presence.opacity(now);
            let pk_prog = self.picker_presence.progress(now);
            let pk_interactive = want_picker && self.picker_presence.accepts_input(now);
            let snapshot = if want_picker {
                self.picker.as_ref().map(picker::Options::snapshot)
            } else {
                self.closing_picker.clone()
            };
            if let Some(snapshot) = snapshot {
                let menu = self.render_picker_snapshot(
                    &snapshot,
                    self.session(),
                    colors,
                    pk_interactive,
                    viewport,
                    cx,
                );
                stage = stage.child(motion::project(
                    menu,
                    0.96 + 0.04 * pk_prog,
                    point(px(0.), px(6. * (1. - pk_prog))),
                    pk_op,
                    true,
                ));
            }
        }
        self.regions.apply(stage)
    }
}

pub(super) fn wave_ink(p: Palette) -> Hsla {
    if p.dark { p.blue } else { rgb(0x1d4ed8).into() }
}

pub(super) fn control_face(
    action: Action,
    p: Palette,
    metrics: CapsuleMetrics,
) -> (Stateful<Div>, Hsla) {
    let confirm = action == Action::Confirm;
    let colors = CapsuleColors::for_theme(p.dark);
    let (bg, hover) = if confirm {
        (colors.control_confirm_bg, colors.control_confirm_hover)
    } else {
        (colors.control_cancel_bg, colors.control_cancel_hover)
    };
    let close_ink: Hsla = if p.dark { p.text } else { rgb(0x525d6e).into() };
    let face = row()
        .id(if confirm { "confirm" } else { "cancel" })
        .size(px(metrics.button_size))
        .rounded_full()
        .justify_center()
        .flex_shrink_0()
        .bg(bg)
        .child(if confirm {
            capsule_icon("check", metrics.confirm_icon, white())
        } else {
            capsule_icon("close", metrics.cancel_icon, close_ink)
        });
    (face, hover)
}

pub(super) fn pill_surface(width: f32, p: Palette, metrics: CapsuleMetrics) -> Stateful<Div> {
    let colors = CapsuleColors::for_theme(p.dark);
    row()
        .id("capsule")
        .relative()
        .justify_center()
        .flex_shrink_0()
        .w(px(width))
        .h(px(metrics.classic_pill_height))
        .border_1()
        .border_color(colors.pill_border)
        .bg(colors.pill_bg)
        .rounded_full()
        .shadow(vec![shadow(p.dark)])
        .overflow_hidden()
}

#[cfg(test)]
mod tests {
    use super::{
        CapsuleColors, CapsuleMetrics, Language, clamp_badge_widths, translation_badge_title,
    };

    #[test]
    fn reveal_lifecycle_survives_rapid_session_switches_without_getting_stuck_transparent() {
        use super::RevealLifecycle;

        // Switch before first render consumed reveal_gen.
        let mut lc = RevealLifecycle::default();
        lc.arm();
        let before_render_gen = lc.generation;
        let mut switched = lc.next_session_switch();
        assert!(switched.generation > before_render_gen);
        assert_eq!(switched.reveal_gen, Some(switched.generation));
        assert!(switched.awaiting_reveal);
        assert!(!switched.complete_reveal(before_render_gen));
        let token = switched.take_for_render().expect("reveal token must survive switch");
        assert!(switched.awaiting_reveal);

        // Switch after render consumed reveal_gen but before on_next_frame fired.
        let mut switched_again = switched.next_session_switch();
        assert!(!switched_again.complete_reveal(token));
        let token2 = switched_again
            .take_for_render()
            .expect("second session must re-arm reveal while still hidden");
        assert!(switched_again.complete_reveal(token2));
        assert!(!switched_again.awaiting_reveal);

        // Switch after window is already revealed must not schedule redundant reveal.
        let mut already_visible = switched_again.next_session_switch();
        assert_eq!(already_visible.reveal_gen, None);
        assert!(!already_visible.awaiting_reveal);
        assert!(already_visible.take_for_render().is_none());

        // Park cancels pending reveal; reuse starts a new generation armed for reveal.
        let mut reused = already_visible.next_reused();
        assert!(reused.awaiting_reveal);
        let reused_token = reused.take_for_render().expect("reused panel must reveal");
        reused.park();
        assert!(!reused.awaiting_reveal);
        assert_eq!(reused.reveal_gen, None);
        assert!(!reused.complete_reveal(reused_token));
    }

    #[test]
    fn capsule_colors_stay_fully_opaque_with_distinct_interactive_states() {
        for dark in [false, true] {
            let c = CapsuleColors::for_theme(dark);
            for (name, color) in [
                ("pill_bg", c.pill_bg),
                ("pill_border", c.pill_border),
                ("badge_bg", c.badge_bg),
                ("badge_open", c.badge_open),
                ("badge_hover", c.badge_hover),
                ("badge_active", c.badge_active),
                ("badge_border", c.badge_border),
                ("badge_open_border", c.badge_open_border),
                ("badge_error_bg", c.badge_error_bg),
                ("badge_error_border", c.badge_error_border),
                ("picker_bg", c.picker_bg),
                ("picker_border", c.picker_border),
                ("picker_row_bg", c.picker_row_bg),
                ("picker_row_highlighted", c.picker_row_highlighted),
                ("picker_row_hover", c.picker_row_hover),
                ("picker_row_active", c.picker_row_active),
                ("rear_bg", c.rear_bg),
                ("rear_border", c.rear_border),
                ("notice_bg", c.notice_bg),
                ("notice_border", c.notice_border),
                ("notice_error_border", c.notice_error_border),
                ("control_cancel_bg", c.control_cancel_bg),
                ("control_cancel_hover", c.control_cancel_hover),
                ("control_cancel_active", c.control_cancel_active),
                ("control_confirm_bg", c.control_confirm_bg),
                ("control_confirm_hover", c.control_confirm_hover),
                ("control_confirm_active", c.control_confirm_active),
            ] {
                assert_eq!(color.a, 1.0, "dark={dark}: {name} must stay opaque");
            }
            assert_ne!(c.badge_hover, c.badge_bg);
            assert_ne!(c.badge_active, c.badge_hover);
            assert_ne!(c.badge_open, c.badge_bg);
            assert_ne!(c.picker_row_hover, c.picker_row_bg);
            assert_ne!(c.picker_row_hover, c.picker_row_highlighted);
            assert_ne!(c.picker_row_active, c.picker_row_hover);
            assert_ne!(c.control_cancel_hover, c.control_cancel_bg);
            assert_ne!(c.control_cancel_active, c.control_cancel_hover);
            assert_ne!(c.control_confirm_hover, c.control_confirm_bg);
            assert_ne!(c.control_confirm_active, c.control_confirm_hover);
        }
    }

    #[test]
    fn translation_badge_title_canonicalizes_codes_and_avoids_trailing_space() {
        let zh = Language::new("zh-CN");
        assert_eq!(
            translation_badge_title(zh, Some("en")).as_ref(),
            "翻译为 English"
        );
        assert_eq!(translation_badge_title(zh, Some("  ")).as_ref(), "翻译为");
        assert_eq!(translation_badge_title(zh, None).as_ref(), "翻译为");
        let en = Language::new("en");
        assert_eq!(
            translation_badge_title(en, Some("ja")).as_ref(),
            "Translate to 日本語"
        );
    }

    #[test]
    fn badge_widths_stay_within_narrow_viewports() {
        let m = CapsuleMetrics::for_scale(1.0);
        let (row_w, item_w) = clamp_badge_widths(320., m, 2);
        assert_eq!(row_w, 304.);
        assert!(item_w * 2. + 6. <= row_w);
        let (row_single, item_single) = clamp_badge_widths(460., m, 1);
        assert_eq!(row_single, m.badge_row_max_width);
        assert_eq!(item_single, m.badge_max_width);
    }

    #[test]
    fn style_picker_query_is_deferred_while_starting_and_inactive() {
        let base = |phase: &str, warming: bool, skip_auto_style: bool| openless_capsule::Frame {
            session_id: "s1".into(),
            sequence: 1,
            state: openless_capsule::CapsulePopupState {
                phase: phase.into(),
                warming,
                skip_auto_style,
                ..Default::default()
            },
            transcript: String::new(),
            show_transcript: false,
            transcript_hidden: false,
            transcript_font_size: 14.,
            transcript_style: openless_capsule::TranscriptStyle::Default,
            processing_count: 0,
            processing_translation: false,
            processing_session_id: None,
            theme: openless_capsule::ThemeMode::Light,
            leaving: false,
            interactive: true,
        };
        assert!(!super::should_query_style_picker(&base("recording", true, true)));
        assert!(!super::should_query_style_picker(&base("recording", false, false)));
        assert!(!super::should_query_style_picker(&base("transcribing", false, true)));
        assert!(!super::should_query_style_picker(&base("completed", false, true)));
        let mut selection = base("recording", false, true);
        selection.state.selection_polish = true;
        assert!(!super::should_query_style_picker(&selection));
        let mut leaving = base("recording", false, true);
        leaving.leaving = true;
        assert!(!super::should_query_style_picker(&leaving));
        assert!(super::should_query_style_picker(&base("recording", false, true)));
    }

    #[test]
    fn warming_controls_are_interactive_for_matching_session_and_guard_double_stop() {
        use openless_capsule::{Action, CapsulePopupState, Frame, ThemeMode, TranscriptStyle};
        use openless_core::SessionId;

        let id1 = SessionId::new();
        let id2 = SessionId::new();
        let rear_id = SessionId::new();
        let make_frame =
            |session: SessionId, phase: &str, warming: bool, interactive: bool, leaving: bool| {
                Frame {
                    session_id: session.to_string(),
                    sequence: 1,
                    state: CapsulePopupState {
                        phase: phase.into(),
                        warming,
                        ..Default::default()
                    },
                    transcript: String::new(),
                    show_transcript: false,
                    transcript_hidden: false,
                    transcript_font_size: 14.,
                    transcript_style: TranscriptStyle::Default,
                    processing_count: 1,
                    processing_translation: false,
                    processing_session_id: Some(rear_id.to_string()),
                    theme: ThemeMode::Light,
                    leaving,
                    interactive,
                }
            };

        let warm = make_frame(id1, "recording", true, true, false);
        let mut submitted = super::SubmittedControls::default();
        assert_eq!(
            super::control_interactive(&warm, Some(id1), submitted, Action::Cancel, 1.0),
            (true, false)
        );
        assert_eq!(
            super::control_interactive(&warm, Some(id1), submitted, Action::Confirm, 1.0),
            (true, false)
        );

        // First confirm queues stop once; second confirm is blocked while cancel stays live.
        assert!(submitted.can_send(id1, Action::Confirm));
        submitted.record(id1, Action::Confirm);
        assert!(!submitted.can_send(id1, Action::Confirm));
        assert!(submitted.can_send(id1, Action::Cancel));
        assert_eq!(
            super::control_interactive(&warm, Some(id1), submitted, Action::Confirm, 1.0),
            (false, true)
        );
        assert_eq!(
            super::control_interactive(&warm, Some(id1), submitted, Action::Cancel, 1.0),
            (true, false)
        );

        // Cancelling blocks any subsequent confirm or duplicate cancel for that session.
        submitted.record(id1, Action::Cancel);
        assert!(!submitted.can_send(id1, Action::Confirm));
        assert!(!submitted.can_send(id1, Action::Cancel));
        assert!(!super::control_interactive(&warm, Some(id1), submitted, Action::Confirm, 1.0).0);
        assert!(!super::control_interactive(&warm, Some(id1), submitted, Action::Cancel, 1.0).0);

        // Rear cancel is tracked by its own session id and never blocks foreground controls.
        assert!(submitted.can_send(rear_id, Action::Cancel));
        submitted.record(rear_id, Action::Cancel);
        assert!(!submitted.can_send(rear_id, Action::Cancel));
        assert!(!submitted.can_send(id1, Action::Cancel));
        assert!(!submitted.can_send(id1, Action::Confirm));
        assert!(submitted.can_send(id2, Action::Confirm));
        assert!(submitted.can_send(id2, Action::Cancel));

        // Stale/invalid/non-interactive/leaving/completed frames stay non-interactive.
        let fresh = super::SubmittedControls::default();
        assert!(!super::control_interactive(&warm, None, fresh, Action::Confirm, 1.0).0);
        assert!(!super::control_interactive(&warm, Some(id1), fresh, Action::Confirm, 0.1).0);
        let preview = make_frame(id1, "recording", true, false, false);
        assert!(!super::control_interactive(&preview, Some(id1), fresh, Action::Cancel, 1.0).0);
        let leaving = make_frame(id1, "recording", true, true, true);
        assert!(!super::control_interactive(&leaving, Some(id1), fresh, Action::Confirm, 1.0).0);
        let done = make_frame(id1, "completed", false, true, false);
        assert!(!super::control_interactive(&done, Some(id1), fresh, Action::Cancel, 1.0).0);
    }

    #[test]
    fn warming_uses_zero_level_while_ready_and_preview_preserve_metering() {
        assert_eq!(super::recording_level(true, 0, 0.5, false, 0.9), 0.0);
        assert_eq!(super::recording_level(true, 5, 0.5, false, 0.9), 0.0);
        assert_eq!(super::recording_level(true, 5, 0.5, true, 0.9), 0.0);
        assert_eq!(super::recording_level(false, 5, 0.5, false, 0.42), 0.42);
        assert!(super::recording_level(false, 0, 0.5, false, 0.0) > 0.0);
    }

    #[test]
    fn warming_spinner_fits_the_wave_slot_at_every_scale() {
        for scale in [0.75, 0.80, 0.85, 0.90, 1.00, 1.10, 1.25, 1.50] {
            let m = super::CapsuleMetrics::for_scale(scale);
            assert!(super::warming_spinner_size(m, false) <= m.classic_wave_height);
            assert!(super::warming_spinner_size(m, true) <= m.siri_wave_height);
        }
    }

    fn control_frame(
        session: openless_core::SessionId,
        sequence: u64,
        warming: bool,
        rear: Option<openless_core::SessionId>,
    ) -> openless_capsule::Frame {
        use openless_capsule::{CapsulePopupState, Frame, ThemeMode, TranscriptStyle};
        let state = CapsulePopupState {
            phase: "recording".into(),
            warming,
            ..Default::default()
        };
        Frame {
            session_id: session.to_string(),
            sequence,
            state,
            transcript: String::new(),
            show_transcript: false,
            transcript_hidden: false,
            transcript_font_size: 14.,
            transcript_style: TranscriptStyle::Default,
            processing_count: usize::from(rear.is_some()),
            processing_translation: false,
            processing_session_id: rear.map(|id| id.to_string()),
            theme: ThemeMode::Light,
            leaving: false,
            interactive: true,
        }
    }

    async fn recv_control(
        rx: &async_channel::Receiver<crate::HostMessage>,
    ) -> (openless_core::SessionId, bool) {
        let msg = tokio::time::timeout(std::time::Duration::from_secs(1), rx.recv())
            .await
            .expect("control timeout")
            .expect("channel closed");
        match msg {
            crate::HostMessage::RecordingControl(id, cancel) => (id, cancel),
            _ => panic!("expected RecordingControl"),
        }
    }

    #[test]
    fn submit_recording_control_fast_path_closed_stale_and_duplicates() {
        use crate::HostMessage::RecordingControl;
        use openless_capsule::Action::{Cancel, Confirm};
        use openless_core::SessionId;
        use super::{ControlDispatch, submit_recording_control as submit};

        for warming in [true, false] {
            let (id, other) = (SessionId::new(), SessionId::new());
            let (key, other_key) = (id.to_string(), other.to_string());
            let frame = control_frame(id, 1, warming, None);
            let ready = control_frame(id, 2, false, None);
            let (closed_tx, closed_rx) = async_channel::bounded(1);
            drop(closed_rx);
            let mut submitted = ControlDispatch::default();
            assert!(!submit(
                &frame,
                &key,
                1,
                Confirm,
                &mut submitted,
                &closed_tx
            ));
            assert_eq!(submitted.sent, super::SubmittedControls::default());
            let (tx, rx) = async_channel::bounded(2);
            assert!(!submit(&frame, "bad-id", 1, Confirm, &mut submitted, &tx));
            assert!(!submit(&frame, &other_key, 1, Confirm, &mut submitted, &tx));
            assert!(!submit(&frame, &key, 2, Cancel, &mut submitted, &tx));
            assert_eq!(submitted.sent, super::SubmittedControls::default());
            assert!(rx.try_recv().is_err());
            assert!(submit(&frame, &key, 1, Confirm, &mut submitted, &tx));
            assert!(matches!(rx.try_recv(), Ok(RecordingControl(s, false)) if s == id));
            assert!(!submit(&ready, &key, 2, Confirm, &mut submitted, &tx));
            assert!(submit(&ready, &key, 2, Cancel, &mut submitted, &tx));
            assert!(matches!(rx.try_recv(), Ok(RecordingControl(s, true)) if s == id));
            assert!(!submit(&ready, &key, 2, Cancel, &mut submitted, &tx));
            assert!(!submit(&ready, &key, 2, Confirm, &mut submitted, &tx));
            assert!(rx.try_recv().is_err());
        }
    }

    #[tokio::test]
    async fn freed_slot_cannot_let_cancel_overtake_the_queued_stop() {
        use crate::HostMessage::UsageChanged;
        use openless_capsule::Action::{Cancel, Confirm};
        let session = openless_core::SessionId::new();
        let frame = control_frame(session, 1, true, None);
        let (tx, rx) = async_channel::bounded(1);
        let mut dispatch = super::ControlDispatch::default();
        let mut click = |action| {
            super::submit_recording_control(
                &frame,
                &frame.session_id,
                1,
                action,
                &mut dispatch,
                &tx,
            )
        };
        assert!(tx.try_send(UsageChanged).is_ok());
        assert!(click(Confirm));
        // Free the slot before the sender has had a chance to run.
        assert!(matches!(rx.try_recv(), Ok(UsageChanged)));
        assert!(click(Cancel));
        assert!(!click(Cancel));
        assert_eq!(recv_control(&rx).await, (session, false));
        assert_eq!(recv_control(&rx).await, (session, true));
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn submit_recording_control_full_drains_original_and_cancel_after_stop() {
        use crate::HostMessage::UsageChanged;
        use openless_capsule::Action::{Cancel, Confirm};
        use openless_core::SessionId;
        use super::{ControlDispatch, submit_recording_control as submit};

        for warming in [true, false] {
            let (id, rear, next_id) = (SessionId::new(), SessionId::new(), SessionId::new());
            let (key, rear_key) = (id.to_string(), rear.to_string());
            let frame = control_frame(id, 0, warming, Some(rear));
            let ready = control_frame(id, 1, false, Some(rear));
            let next = control_frame(next_id, 2, true, None);
            let (tx, rx) = async_channel::bounded(1);
            assert!(tx.try_send(UsageChanged).is_ok());
            let mut submitted = ControlDispatch::default();
            assert!(submit(&frame, &key, 0, Confirm, &mut submitted, &tx));
            tokio::task::yield_now().await;
            assert!(!submit(&ready, &key, 1, Confirm, &mut submitted, &tx));
            assert!(!submit(&next, &key, 0, Cancel, &mut submitted, &tx));
            assert!(submit(&frame, &key, 0, Cancel, &mut submitted, &tx));
            tokio::task::yield_now().await;
            assert!(!submit(&frame, &key, 0, Cancel, &mut submitted, &tx));
            assert!(submit(&frame, &rear_key, 0, Cancel, &mut submitted, &tx));
            tokio::task::yield_now().await;
            assert!(!submit(&frame, &rear_key, 0, Cancel, &mut submitted, &tx));
            assert!(matches!(rx.recv().await, Ok(UsageChanged)));
            assert_eq!(recv_control(&rx).await, (id, false));
            assert_eq!(recv_control(&rx).await, (id, true));
            assert_eq!(recv_control(&rx).await, (rear, true));
            assert!(rx.try_recv().is_err());
            assert!(tx.try_send(UsageChanged).is_ok());
            let mut cancel_first = ControlDispatch::default();
            assert!(submit(&frame, &key, 0, Cancel, &mut cancel_first, &tx));
            assert!(!submit(&ready, &key, 1, Confirm, &mut cancel_first, &tx));
            assert!(matches!(rx.recv().await, Ok(UsageChanged)));
            assert_eq!(recv_control(&rx).await, (id, true));
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn processing_pill_body_never_triggers_implicit_cancel() {
        for phase in ["recording", "transcribing", "polishing", "inserting", "completed", "error"] {
            assert_eq!(super::pill_body_action(phase), None, "phase={phase}");
        }
        assert!(super::processing("transcribing"));
        assert!(super::processing("polishing"));
    }
}

#[cfg(test)]
mod smart_mic_tests {
    use super::smart_mic_title;
    use crate::locale::{LANGUAGES, Language};
    use openless_core::{SmartMicFallbackReason, SmartMicMode, SmartMicStatus};

    #[test]
    fn every_locale_distinguishes_partial_start_disconnect_and_total_loss() {
        for (code, _) in LANGUAGES {
            let lang = Language::new(code);
            let mut status = SmartMicStatus {
                mode: SmartMicMode::SingleDeviceFallback,
                active_device: Some("Office".into()),
                healthy_count: 1,
                total_count: 2,
                fallback_reason: Some(SmartMicFallbackReason::PartialOpenFailed),
            };
            let partial = smart_mic_title(&status, lang);
            status.fallback_reason = Some(SmartMicFallbackReason::DeviceDisconnected);
            let disconnected = smart_mic_title(&status, lang);
            assert_ne!(partial, disconnected);
            for title in [partial, disconnected] {
                assert!(title.contains("1/2") && title.contains("Office"));
                assert!(!title.contains("desktop."));
            }
            status.healthy_count = 0;
            status.active_device = None;
            let lost = smart_mic_title(&status, lang);
            assert!(!lost.contains("desktop.") && !lost.contains("Office"));
            assert_ne!(lost, lang.t("settings.recording.microphoneSystemDefault"));
        }
    }
}
