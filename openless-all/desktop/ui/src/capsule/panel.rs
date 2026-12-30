mod picker;
use super::{draw, platform};
use crate::motion::{self, Effect, Surface};
use crate::{Desktop, locale::Language, widgets::*};
use gpui::{prelude::*, *};
use openless_capsule::{Action, Frame, ThemeMode};
use openless_core::{DictationStyleSelection, SessionId, ports::CapsuleMenu as Picker};
use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
struct BadgeCache {
    style_title: Option<SharedString>,
    translation_title: Option<SharedString>,
    ref_title: Option<SharedString>,
    smart_mic_title: Option<SharedString>,
    smart_mic_fallback: bool,
    rear_title: Option<SharedString>,
}

fn smart_mic_title(status: &openless_core::SmartMicStatus, lang: Language) -> SharedString {
    use openless_core::SmartMicFallbackReason::*;
    if status.healthy_count == 0 {
        return lang.t("desktop.smartMicBadgeLost");
    }
    let device = status.active_device.as_deref().filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| lang.t("settings.recording.microphoneSystemDefault").to_string());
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
        let translation_title = state.translation_active.then(|| {
            SharedString::from(format!(
                "{} {}",
                lang.t("capsule.translateTo"),
                state.translation_target.as_deref().unwrap_or_default()
            ))
        });
        let ref_title = (state.reference_count > 0 || state.reference_notice.is_some()).then(|| {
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
        let smart_mic = if state.phase == "recording" && !state.selection_polish && frame.interactive {
            desktop.core.latest_smart_mic_status()
                .filter(|(id, _)| id.is_some_and(|id| id.to_string() == frame.session_id))
                .map(|(_, status)| status)
        } else { None };
        let smart_mic_fallback = smart_mic.as_ref().is_some_and(openless_core::SmartMicStatus::is_fallback);
        let smart_mic_title = smart_mic.as_ref().map(|status| smart_mic_title(status, lang));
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
    picker_notice: Option<SharedString>,
    picker_notice_task: Option<Task<()>>,
    picker_surface: Surface,
    style_picker_enabled: bool,
    satellite: Surface,
    badges: Surface,
    rail_surface: Surface,
    badge_cache: BadgeCache,
    palette_cache: Option<(bool, Palette)>,
    lens: Vec<(SharedString, f32)>,
}

pub(super) fn processing(phase: &str) -> bool {
    matches!(phase, "transcribing" | "polishing" | "inserting")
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
/// GPUI treats `blur_radius` as Gaussian `1σ` and expands the shadow quad by `3σ`.
/// Keep `|offset.x| + spread + 3 * blur <= 10px` and `offset.y + spread + 3 * blur <= 12px`
/// so the shadow never clips at the transcript rail (`10px` side margin), floating card
/// (`p = 12px`), or capsule (`pb = 16px`) popup window edges.
pub(super) fn shadow(dark: bool) -> BoxShadow {
    BoxShadow {
        offset: point(px(0.), px(1.5)),
        blur_radius: px(3.),
        spread_radius: px(0.),
        color: if dark {
            black().opacity(0.24)
        } else {
            rgba(0x0f172a18).into()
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
        let reduced = platform::reduced_motion();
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
        Self {
            style_picker_enabled: desktop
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
            regions: Default::default(),
            picker: None,
            picker_notice: None,
            picker_notice_task: None,
            picker_surface: Default::default(),
            satellite: Default::default(),
            badges: Default::default(),
            rail_surface: Default::default(),
            badge_cache,
            palette_cache: None,
            lens: Vec::new(),
        }
    }
    pub(super) fn request_level(&mut self, cx: &mut Context<Self>) {
        if !self.scheduled {
            self.scheduled = true;
            cx.notify()
        }
    }
    pub fn present(&mut self, frame: Rc<Frame>, lang: Language) {
        if self.frame.session_id != frame.session_id
            || self.frame.state.selection_polish != frame.state.selection_polish
        {
            let both_selection =
                self.frame.state.selection_polish && frame.state.selection_polish;
            let both_dictation =
                !self.frame.state.selection_polish && !frame.state.selection_polish;
            let mut next = Self::new(self.desktop.clone(), frame, lang, self.meter.clone());
            let now = self.created.elapsed().as_secs_f64();
            if both_dictation {
                next.motion.handoff(&self.motion, now);
            } else if both_selection {
                next.motion.handoff_presence(&self.motion, now);
            }
            next.regions = self.regions.clone();
            *self = next;
            return;
        }
        let now = Instant::now();
        if frame.state.phase != self.frame.state.phase {
            self.phase_at = now;
            self.picker = None;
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
            self.picker = None;
        }
        if self.frame.state != frame.state || self.lang.code != lang.code {
            self.label = None;
        }
        self.style_picker_enabled = frame.state.skip_auto_style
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
            if !s.frame.accepts(&key, seq, action) {
                return;
            }
            let Ok(id) = uuid::Uuid::parse_str(&key) else {
                return;
            };
            let id = SessionId::from_uuid(id);
            let _ = s
                .desktop
                .messages
                .try_send(crate::HostMessage::RecordingControl(
                    id,
                    action == Action::Cancel,
                ));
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
    fn control(&self, action: Action, p: Palette, alpha: f32, cx: &Context<Self>) -> Stateful<Div> {
        let (face, hover) = control_face(action, p);
        let active = self.frame.interactive
            && self.frame.state.phase == "recording"
            && !self.frame.leaving
            && !self.frame.state.warming
            && alpha > 0.15;
        face.opacity(alpha).when(active, |d| {
            self.regions
                .mark(d)
                .cursor_pointer()
                .hover(move |d| d.bg(hover))
                .active(|d| d.opacity(0.74))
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

    fn selection_notice(&self, now: f64, dark: bool, width: f32) -> Stateful<Div> {
        let state = &self.frame.state;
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
        let bg: Hsla = if dark {
            rgba(0x1b222cee).into()
        } else {
            rgba(0xfafafaee).into()
        };
        let border: Hsla = if failed {
            rgba(if dark { 0xff70666b } else { 0xdc262655 }).into()
        } else if dark {
            rgba(0xffffff24).into()
        } else {
            rgba(0x4f5b7338).into()
        };
        let indicator = row().size(px(14.)).justify_center().flex_shrink_0().child(
            if running {
                let turns = if self.reduced {
                    0.
                } else {
                    (now / 0.75).fract() as f32
                };
                draw::spinner(turns, accent).into_any_element()
            } else if completed {
                icon("check", 14., accent).into_any_element()
            } else if failed {
                icon("alert", 14., accent).into_any_element()
            } else {
                div()
                    .size(px(6.))
                    .rounded_full()
                    .bg(accent)
                    .into_any_element()
            },
        );
        row()
            .id("selection-notice")
            .w(px(width))
            .h(px(34.))
            .max_w(px(360.))
            .px(px(14.))
            .gap(px(8.))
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
                    .text_size(px(13.))
                    .line_height(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(accent)
                    .child(text),
            )
    }

    fn pill(&self, p: Palette, now: f64, heights: [f32; 11], cx: &Context<Self>) -> Stateful<Div> {
        let state = &self.frame.state;
        let running = processing(&state.phase);
        let ink = if state.phase == "error" {
            if p.dark { p.red } else { rgb(0xc92d36).into() }
        } else {
            wave_ink(p)
        };
        let width = self.motion.width.value(now);
        let mut pill = pill_surface(width, p);
        if let Some((value, alpha)) = self.motion.sweep.sample(now) {
            pill = pill.child(draw::sweep(value, now as f32, alpha, p.dark));
        }
        let layer = self.motion.layer.value(now);
        let entrance = self.motion.entrance.value(now);
        let shift = motion::config().toolbar_slide_px * (1. - entrance);
        let controls = self.motion.actions.value(now)
            * layer
            * (motion::TOOLBAR_BUTTON_OPACITY_FROM
                + (1. - motion::TOOLBAR_BUTTON_OPACITY_FROM) * entrance);
        if layer > 0. {
            pill = pill.child(div().opacity(layer).child(draw::waveform(heights, ink)));
        }
        if controls > 0. {
            let edge = 3. + (width - 116.) / 2.;
            pill = pill
                .child(
                    self.control(Action::Cancel, p, controls, cx)
                        .absolute()
                        .left(px(edge - shift))
                        .top(px(3.)),
                )
                .child(
                    self.control(Action::Confirm, p, controls, cx)
                        .absolute()
                        .right(px(edge + shift))
                        .top(px(3.)),
                );
        }
        let status = self.motion.status.value(now);
        if status > 0.
            && let Some((slow, title, advance)) = &self.label
        {
            let area = (width - 24.).max(1.);
            let mut message = row()
                .absolute()
                .top(px(2.))
                .h(px(26.))
                .w(px(area))
                .left(px(11.))
                .justify_center()
                .overflow_hidden()
                .opacity(status);
            if (*advance > area || *slow) && !self.reduced {
                let offset = if *slow {
                    let elapsed = self
                        .started
                        .map_or(0., |start| start.elapsed().as_secs_f32());
                    ((elapsed - 4.2).max(0.) / 5.4).fract() * (advance + 26.)
                } else {
                    ((self.phase_at.elapsed().as_secs_f32() - 0.55).max(0.) * 34.) % (advance + 26.)
                };
                message = message.child(
                    row()
                        .absolute()
                        .left(px(-offset))
                        .gap(px(26.))
                        .flex_shrink_0()
                        .child(line(title.clone(), 12., ink))
                        .child(line(title.clone(), 12., ink)),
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
                        line(text.clone(), 12., color),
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
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title.clone()),
                    ),
                );
            }
            pill = pill.child(message);
        }
        if running && self.frame.interactive && !self.frame.leaving {
            pill = self
                .regions
                .mark(pill)
                .cursor_pointer()
                .on_click(self.activate(Action::Cancel, false, cx));
        }
        pill
    }

    fn badges(&self, p: Palette, offset: f32, cx: &Context<Self>) -> Div {
        let state = &self.frame.state;
        let mut row = row()
            .absolute()
            .bottom(px(offset))
            .gap(px(6.))
            .justify_center()
            .max_w(px(444.));
        let badge = |id: &'static str| {
            crate::widgets::row()
                .id(id)
                .gap(px(5.))
                .px(px(10.))
                .h(px(28.))
                .rounded_full()
                .bg(p.bg.opacity(0.96))
                .border_1()
                .border_color(p.line.opacity(0.85))
                .shadow(vec![shadow(p.dark)])
        };
        for (picker, id, title) in [
            (Picker::Style, "style", self.badge_cache.style_title.clone()),
            (
                Picker::Language,
                "translation",
                self.badge_cache.translation_title.clone(),
            ),
        ] {
            if let Some(title) = title {
                let supports_picker = self.frame.interactive
                    && state.phase == "recording"
                    && (picker != Picker::Style || self.style_picker_enabled);
                let enabled = supports_picker && !state.warming;
                row = row.child(
                    badge(id)
                        .max_w(px(170.))
                        .overflow_hidden()
                        .child(line(title, 12., p.blue))
                        .when(supports_picker, |d| {
                            d.child(
                                crate::widgets::row()
                                    .size(px(11.))
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(icon(
                                        "chevDown",
                                        11.,
                                        p.blue.opacity(if enabled { 1. } else { 0. }),
                                    )),
                            )
                        })
                        .when(enabled, |d| {
                            self.regions
                                .mark(d)
                                .cursor_pointer()
                                .hover(move |d| d.bg(p.subtle))
                                .on_click(
                                    cx.listener(move |s, _, _, cx| s.toggle_picker(picker, cx)),
                                )
                        }),
                );
            }
        }
        if let Some(title) = self.badge_cache.smart_mic_title.clone() {
            let fallback = self.badge_cache.smart_mic_fallback;
            let tint = if fallback {
                Hsla::from(rgb(if p.dark { 0xf59e0b } else { 0xb45309 }))
            } else {
                p.text
            };
            row = row.child(
                badge("smart-mic")
                    .max_w(px(195.))
                    .overflow_hidden()
                    .when(fallback, |d| d.border_color(tint.opacity(0.45)))
                    .child(icon("mic", 13., tint))
                    .child(div().min_w_0().truncate().text_size(px(12.)).text_color(tint).child(title)),
            );
        }
        if let Some(title) = self.badge_cache.ref_title.clone() {
            row = row.child(
                badge("refs")
                    .child(icon("paperclip", 13., p.text))
                    .child(line(title, 12., p.text)),
            );
        }
        if let Some(err) = self.picker_notice.clone() {
            row = row.child(
                badge("picker-error")
                    .max_w(px(260.))
                    .overflow_hidden()
                    .border_color(p.red.opacity(0.45))
                    .child(icon("alert", 13., p.red))
                    .child(line(err, 12., p.red)),
            );
        }
        row
    }
}

impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        w.set_rem_size(px(16.));
        self.reduced = platform::reduced_motion();
        let instant = Instant::now();
        let now = instant.duration_since(self.created).as_secs_f64();
        let dt = instant.duration_since(self.last).as_secs_f32();
        self.last = instant;
        let state = &self.frame.state;
        let recording = state.phase == "recording";
        let running = processing(&state.phase);
        if state.selection_polish {
            let dark = self.dark(w);
            let notice_text = self.selection_notice_text();
            let text_w = measure(w, notice_text.as_ref(), 13.);
            let target_w = (text_w + 54.).clamp(116., 360.);
            let motion = self.motion.update(&self.frame, now, target_w, None, self.reduced);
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
                .pb(px(16.))
                .child(motion::project(
                    self.selection_notice(now, dark, notice_w),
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
        let p = match self.palette_cache {
            Some((d, pal)) if d == dark => pal,
            _ => {
                let pal = Palette::new(dark);
                self.palette_cache = Some((dark, pal));
                pal
            }
        };
        if !recording
            && self
                .label
                .as_ref()
                .is_none_or(|(was_slow, _, _)| *was_slow != slow)
        {
            let title = self.title(slow);
            let advance = measure(w, &title, 12.);
            self.lens.clear();
            if running && !slow && !self.reduced && advance <= 92. {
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
        let target = if self.frame.leaving || state.warming {
            68.
        } else if let Some((_, _, advance)) = &self.label
            && state.phase == "error"
        {
            (advance.ceil() + 28.).clamp(
                116.,
                if self.frame.state.text == "empty_transcript" {
                    444.
                } else {
                    300.
                },
            )
        } else {
            116.
        };
        let t = if self.reduced { 0. } else { now as f32 };
        let level = if state.warming {
            0.022 + 0.018 * (t * 4.).sin()
        } else if self.frame.sequence == 0 {
            0.15 + 0.09 * (t * 6.).sin()
        } else {
            self.meter.get()
        };
        let aurora = self.frame.transcript_style == openless_capsule::TranscriptStyle::Aurora;
        let has_text = self.frame.show_transcript
            && !self.frame.transcript_hidden
            && !self.frame.transcript.is_empty();
        let caption = if aurora {
            let present = super::rail::aurora_band_present(
                self.frame.show_transcript,
                self.frame.transcript_hidden,
                state.selection_polish,
                self.frame.leaving,
                &state.phase,
                state.warming,
            );
            let settled = matches!(state.phase.as_str(), "transcribing" | "polishing");
            self.rail.update_aurora(
                w,
                present,
                settled,
                &self.frame.transcript,
                self.frame.transcript_font_size,
                now,
                dt,
                self.reduced,
            )
        } else if has_text {
            self.rail.update(
                w,
                &self.frame.transcript,
                self.frame.transcript_font_size,
                now,
                dt,
                self.reduced,
            )
        } else {
            self.rail.reset();
            false
        };
        let has_badge = state.translation_active
            || state.skip_auto_style
            || state.reference_count > 0
            || state.reference_notice.is_some()
            || self.badge_cache.smart_mic_title.is_some();
        let badge_y = if aurora {
            if self.rail.aurora_visible(now) {
                super::rail::AURORA_BADGE_Y
            } else {
                72.
            }
        } else if has_text {
            132.
        } else {
            72.
        };
        let motion = self.motion.update(
            &self.frame,
            now,
            target,
            has_badge.then_some(badge_y),
            self.reduced,
        );
        let heights = self.motion.waveform.heights(
            now,
            level,
            recording && !self.frame.leaving,
            self.reduced,
        );
        let marquee = self
            .label
            .as_ref()
            .is_some_and(|(slow, _, advance)| *slow || *advance > target - 24.);
        self.scheduled = motion
            || caption
            || (!self.reduced
                && (marquee
                    || recording
                        && (state.warming
                            || self.motion.waveform.settling()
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
            .pb(px(16.));
        if let Some(text) = self.badge_cache.rear_title.clone()
            && (recording || running)
            && !self.frame.leaving
        {
            let rear = row()
                .id("rear")
                .absolute()
                .bottom(px(44.))
                .min_w(px(60.))
                .max_w(px(96.))
                .overflow_hidden()
                .justify_center()
                .px(px(10.))
                .h(px(22.))
                .pb(px(3.))
                .rounded_full()
                .bg(p.surface)
                .border_1()
                .border_color(p.line)
                .child(
                    line(text, 10., p.secondary)
                        .flex_shrink()
                        .min_w_0()
                        .truncate(),
                )
                .when(
                    self.frame.interactive && self.frame.processing_session_id.is_some(),
                    |d| {
                        self.regions
                            .mark(d)
                            .cursor_pointer()
                            .on_click(self.activate(Action::Cancel, true, cx))
                    },
                );
            stage = stage.child(self.satellite.show((), Effect::Satellite, rear, w));
        } else {
            stage = stage.children(self.satellite.hide(w));
        }
        if aurora {
            stage = stage.children(self.rail.render_aurora(w, p, now, self.reduced));
        }
        stage = stage.child(motion::project(
            self.pill(p, now, heights, cx),
            scale,
            offset,
            opacity,
            true,
        ));
        if !aurora && has_text {
            stage = stage.child(self.rail_surface.show(
                (),
                Effect::Badge,
                self.rail.render(w, p, now, self.reduced),
                w,
            ));
        } else {
            stage = stage.children(self.rail_surface.hide(w));
        }
        if has_badge && !self.frame.leaving {
            let badges = self.badges(p, self.motion.badge_bottom.value(now), cx);
            stage = stage.child(self.badges.show((), Effect::Badge, badges, w));
        } else {
            stage = stage.children(self.badges.hide(w));
        }
        if self.picker.is_some() && self.frame.interactive && recording {
            if let Some(menu) = self.picker_view(p, cx) {
                stage = stage.child(self.picker_surface.show(
                    (),
                    Effect::Menu(motion::MenuOrigin::BottomCenter),
                    menu,
                    w,
                ));
            }
        } else {
            stage = stage.children(self.picker_surface.hide(w));
        }
        self.regions.apply(stage)
    }
}

pub(super) fn wave_ink(p: Palette) -> Hsla {
    if p.dark {
        p.blue
    } else {
        rgb(0x1d4ed8).into()
    }
}

pub(super) fn control_face(action: Action, p: Palette) -> (Stateful<Div>, Hsla) {
    let confirm = action == Action::Confirm;
    let (bg, hover): (Hsla, Hsla) = if confirm {
        if p.dark {
            (p.accent(), rgb(0x2563eb).into())
        } else {
            (rgba(0x2563ebff).into(), rgba(0x1d4ed8ff).into())
        }
    } else if p.dark {
        (white().opacity(0.11), white().opacity(0.20))
    } else {
        (rgba(0x66748b1a).into(), rgba(0x66748b2e).into())
    };
    let close_ink: Hsla = if p.dark {
        p.text
    } else {
        rgb(0x525d6e).into()
    };
    let face = row()
        .id(if confirm { "confirm" } else { "cancel" })
        .size(px(24.))
        .rounded_full()
        .justify_center()
        .flex_shrink_0()
        .bg(bg)
        .child(if confirm {
            icon("check", 17., white())
        } else {
            icon("close", 15., close_ink)
        });
    (face, hover)
}

pub(super) fn pill_surface(width: f32, p: Palette) -> Stateful<Div> {
    let (bg, border): (Hsla, Hsla) = if p.dark {
        (p.bg.opacity(0.95), white().opacity(0.14))
    } else {
        (rgba(0xffffffeb).into(), rgba(0x4f5b733d).into())
    };
    row()
        .id("capsule")
        .relative()
        .justify_center()
        .flex_shrink_0()
        .w(px(width))
        .h(px(32.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .rounded_full()
        .shadow(vec![shadow(p.dark)])
        .overflow_hidden()
}

#[cfg(test)]
mod shadow_tests {
    use super::shadow;

    #[test]
    fn capsule_shadow_stays_within_popup_margin() {
        for dark in [false, true] {
            let s = shadow(dark);
            let extent_x = f32::from(s.offset.x).abs()
                + f32::from(s.spread_radius)
                + 3.0 * f32::from(s.blur_radius);
            let extent_y = f32::from(s.offset.y).abs()
                + f32::from(s.spread_radius)
                + 3.0 * f32::from(s.blur_radius);
            assert!(
                extent_x <= 10.0,
                "horizontal shadow extent {extent_x}px clips 10px rail / 12px card popup margin"
            );
            assert!(
                extent_y <= 12.0,
                "vertical shadow extent {extent_y}px clips 12px card / 16px capsule popup margin"
            );
        }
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
