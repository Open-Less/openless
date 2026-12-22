mod picker;
use super::{draw, siri};
use crate::motion::{self, Effect, Surface};
use crate::window_manager::{self, CapsuleMetrics};
use crate::{Desktop, locale::Language, widgets::*};
use gpui::{prelude::*, *};
use openless_capsule::{Action, Frame, ThemeMode};
use openless_core::{CapsuleStyle, DictationStyleSelection, SessionId, ports::CapsuleMenu as Picker};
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
    rear_title: Option<SharedString>,
}

impl BadgeCache {
    fn build(frame: &Frame, lang: Language) -> Self {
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
    style: CapsuleStyle,
    metrics: CapsuleMetrics,
    siri: siri::SiriState,
}

pub(super) fn capsule_icon(name: &str, size_px: f32, color: Hsla) -> Svg {
    icon(name, size_px, color).size(px(size_px))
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
        let badge_cache = BadgeCache::build(&frame, lang);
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
            style: CapsuleStyle::Classic,
            metrics: CapsuleMetrics::default(),
            siri: siri::SiriState::default(),
        }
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
            next.style = self.style;
            next.metrics = self.metrics;
            let now = self.created.elapsed().as_secs_f64();
            if both_dictation {
                next.motion.handoff(&self.motion, now);
                next.siri.handoff(&self.siri);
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
        self.badge_cache = BadgeCache::build(&frame, lang);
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
        let (face, hover) = if self.style == CapsuleStyle::Siri {
            siri::control_face(action == Action::Confirm, p.dark, self.metrics)
        } else {
            control_face(action, p, self.metrics)
        };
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
        let m = self.metrics;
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
            .max_w(px(m.selection_max_width))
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

        let inner_content = if let Some(sample) = siri_sample {
            let mut inner = div().relative().size_full().flex().items_center().justify_center();
            if let Some((progress, alpha)) = sweep_sample {
                inner = inner.child(siri::progress_ribbon(
                    progress,
                    sample.hue_shift,
                    alpha,
                    p.dark,
                ));
            }
            if layer > 0. {
                inner = inner.child(div().opacity(layer).child(siri::waveform(sample, p.dark, m)));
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
                            .child(self.control(Action::Cancel, p, controls, cx)),
                    )
                    .child(
                        row()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .right(px(right_inset))
                            .child(self.control(Action::Confirm, p, controls, cx)),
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
                    (
                        (m.status_pad_x - chrome_inset).max(4.),
                        m.siri_status_inset,
                    )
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
                pill = pill.child(div().opacity(layer).child(draw::waveform(heights, ink, m)));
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
                            .child(self.control(Action::Cancel, p, controls, cx)),
                    )
                    .child(
                        row()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .right(px(right_inset))
                            .child(self.control(Action::Confirm, p, controls, cx)),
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
        let m = self.metrics;
        let mut row = row()
            .absolute()
            .bottom(px(offset))
            .gap(px((6. * m.scale).round().max(4.)))
            .justify_center()
            .max_w(px(m.badge_row_max_width));
        let badge = |id: &'static str| {
            crate::widgets::row()
                .id(id)
                .gap(px(m.badge_gap))
                .px(px(m.badge_pad_x))
                .h(px(m.badge_height))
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
                        .max_w(px(m.badge_max_width))
                        .overflow_hidden()
                        .child(line(title, m.status_font, p.blue))
                        .when(supports_picker, |d| {
                            d.child(
                                crate::widgets::row()
                                    .size(px(m.badge_chev))
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(capsule_icon(
                                        "chevDown",
                                        m.badge_chev,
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
        if let Some(title) = self.badge_cache.ref_title.clone() {
            row = row.child(
                badge("refs")
                    .child(capsule_icon("paperclip", m.badge_icon, p.text))
                    .child(line(title, m.status_font, p.text)),
            );
        }
        if let Some(err) = self.picker_notice.clone() {
            row = row.child(
                badge("picker-error")
                    .max_w(px(m.badge_error_max_width))
                    .overflow_hidden()
                    .border_color(p.red.opacity(0.45))
                    .child(capsule_icon("alert", m.badge_icon, p.red))
                    .child(line(err, m.status_font, p.red)),
            );
        }
        row
    }
}

impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = self.metrics;
        w.set_rem_size(px(m.rem_size));
        self.reduced = window_manager::reduced_motion();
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
            let text_w = measure(w, notice_text.as_ref(), m.selection_font);
            let target_w = m.selection_notice_width(text_w);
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
                .pb(px(m.stage_bottom_pad))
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
        let target = if self.frame.leaving {
            if is_siri {
                m.siri_leaving_width
            } else {
                m.classic_leaving_width
            }
        } else if state.warming {
            if is_siri {
                m.siri_warming_width
            } else {
                m.classic_warming_width
            }
        } else if let Some((_, _, advance)) = &self.label
            && state.phase == "error"
        {
            m.error_pill_width(is_siri, *advance, self.frame.state.text == "empty_transcript")
        } else {
            base_width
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
        let caption_font = (self.frame.transcript_font_size * m.scale).clamp(11., 28.);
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
        } else {
            self.rail.reset();
            false
        };
        let has_badge = state.translation_active
            || state.skip_auto_style
            || state.reference_count > 0
            || state.reference_notice.is_some();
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
        let siri_sample = is_siri.then(|| {
            self.siri.step(
                now,
                level,
                recording && !self.frame.leaving,
                state.warming,
                running && !self.frame.leaving,
                self.reduced,
            )
        });
        let heights = if is_siri {
            [0.; 11]
        } else {
            self.motion.waveform.heights(
                now,
                level,
                recording && !self.frame.leaving,
                self.reduced,
            )
        };
        let marquee = self
            .label
            .as_ref()
            .is_some_and(|(slow, _, advance)| *slow || *advance > target - status_inset);
        self.scheduled = motion
            || caption
            || siri_sample.is_some_and(|s| s.animating)
            || (!self.reduced
                && (marquee
                    || recording
                        && (state.warming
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
        if let Some(text) = self.badge_cache.rear_title.clone()
            && (recording || running)
            && !self.frame.leaving
        {
            let rear = row()
                .id("rear")
                .absolute()
                .bottom(px(m.rear_bottom))
                .min_w(px(m.rear_min_width))
                .max_w(px(m.rear_max_width))
                .overflow_hidden()
                .justify_center()
                .px(px(m.badge_pad_x))
                .h(px(m.rear_height))
                .pb(px((3. * m.scale).round().max(2.)))
                .rounded_full()
                .bg(p.surface)
                .border_1()
                .border_color(p.line)
                .child(
                    line(text, m.rear_font, p.secondary)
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
            stage = stage.children(self.rail.render_aurora(w, p, now, self.reduced, m));
        }
        stage = stage.child(motion::project(
            self.pill(p, now, heights, siri_sample, cx),
            scale,
            offset,
            opacity,
            true,
        ));
        if !aurora && has_text {
            stage = stage.child(self.rail_surface.show(
                (),
                Effect::Badge,
                self.rail.render(w, p, now, self.reduced, m),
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

pub(super) fn control_face(
    action: Action,
    p: Palette,
    metrics: CapsuleMetrics,
) -> (Stateful<Div>, Hsla) {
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
        .h(px(metrics.classic_pill_height))
        .border_1()
        .border_color(border)
        .bg(bg)
        .rounded_full()
        .shadow(vec![shadow(p.dark)])
        .overflow_hidden()
}
