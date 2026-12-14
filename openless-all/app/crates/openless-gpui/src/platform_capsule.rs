//! One layout and interaction model for the native surfaces. Coordinates are logical pixels.
use crate::{Message, locale::Catalog};
use async_channel::Sender;
use openless_core::{
    DictationPhase as Phase, DictationStateSnapshot, DictationStyleSelection, OpenLessBackend,
    SessionId, UserPreferences, shared_types::CapsuleStyle,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub const WIDTH: u32 = 464;
pub const HEIGHT: u32 = 224;
const CENTER: f32 = WIDTH as f32 / 2.;
const BASE: f32 = HEIGHT as f32 - 30.;
const WHITE: u32 = 0xffffffff;
const ENVELOPE: [f32; 11] = [
    0.22, 0.34, 0.48, 0.65, 0.82, 1., 0.82, 0.65, 0.48, 0.34, 0.22,
];
const ENTER: Duration = Duration::from_millis(140);
const MORPH: Duration = Duration::from_millis(250);
const COMPLETE_WAVE: Duration = Duration::from_millis(450);
const EXIT_FADE: Duration = Duration::from_millis(180);

// Colors are straight-alpha RGBA. Button/row pairs are [rest, hover].
struct Palette {
    fill: u32,
    border: Option<(f32, u32)>,
    ink: u32,
    waveform: u32,
    cancel: [u32; 2],
    cancel_ink: u32,
    confirm: [u32; 2],
    confirm_ink: u32,
    error: u32,
    wave: u32,
    row: [u32; 2],
    row_ink: u32,
}

const LIGHT: Palette = Palette {
    fill: 0xffffffeb,
    border: Some((1., 0x4f5b733d)),
    ink: 0x1d4ed8ff,
    waveform: 0x1d4ed8ff,
    cancel: [0x66748b1a, 0x66748b2e],
    cancel_ink: 0x525d6eff,
    confirm: [0x2563ebff, 0x1d4ed8ff],
    confirm_ink: WHITE,
    error: 0xc92d36ff,
    wave: 0x3b82f624,
    row: [WHITE, 0xe5efffff],
    row_ink: 0x222938ff,
};

const DARK: Palette = Palette {
    fill: 0x202734eb,
    border: Some((1., 0xdae7ff42)),
    ink: 0xa7c7ffff,
    waveform: 0xa7c7ffff,
    cancel: [0xe1ebff1a, 0xe1ebff2e],
    cancel_ink: 0xe2eaf7ff,
    confirm: [0x3979f3ff, 0x528effff],
    confirm_ink: WHITE,
    error: 0xff9b99ff,
    wave: 0x60a5fa2e,
    row: [0x202734f5, 0x313d54ff],
    row_ink: 0xf1f5f9ff,
};

const TYPELESS: Palette = Palette {
    fill: 0x18181bff,
    border: Some((0.5, 0x52525bff)),
    ink: 0xfafafaff,
    waveform: WHITE,
    cancel: [0x3f3f46ff, 0x52525bff],
    cancel_ink: 0xfafafaff,
    confirm: [0xfafafaff, 0xfafafad9],
    confirm_ink: 0x18181bff,
    ..DARK
};

const SIRI: Palette = Palette {
    fill: 0x101221fa,
    border: None,
    ink: WHITE,
    cancel: [0x8a9cb630, 0x8a9cb661],
    cancel_ink: WHITE,
    confirm: [0x3578ffff, 0x225de0ff],
    wave: 0x408aff22,
    ..DARK
};

fn opacity(color: u32, factor: f32) -> u32 {
    (color & 0xffffff00) | ((color & 255) as f32 * factor).round() as u32
}

#[derive(Clone, Copy)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    fn centered(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            x: x - w * 0.5,
            y: y - h * 0.5,
            w,
            h,
        }
    }

    pub fn contains(self, x: f32, y: f32) -> bool {
        (self.x..self.x + self.w).contains(&x) && (self.y..self.y + self.h).contains(&y)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Cancel,
    Confirm,
    Picker,
    Page(usize),
    Language(String),
    Style(String),
}

pub struct Layer {
    pub rect: Rect,
    pub color: u32,
    pub radius: f32,
    pub border: Option<(f32, u32)>,
    pub text: Option<(String, f32)>,
}

#[derive(Default)]
pub struct Scene {
    pub layers: Vec<Layer>,
    pub hits: Vec<(Rect, Action)>,
}

impl Scene {
    fn fill(&mut self, rect: Rect, radius: f32, color: u32) {
        self.layers.push(Layer {
            rect,
            radius,
            color,
            border: None,
            text: None,
        });
    }

    fn panel(&mut self, rect: Rect, radius: f32, color: u32, border: Option<(f32, u32)>) {
        for inset in [5., 3., 1.] {
            let shadow = Rect {
                x: rect.x - inset,
                y: rect.y + 2. - inset,
                w: rect.w + inset * 2.,
                h: rect.h + inset * 2.,
            };
            self.fill(shadow, radius + inset, 0x0a163611);
        }
        self.layers.push(Layer {
            rect,
            radius,
            color,
            border,
            text: None,
        });
    }

    fn label(&mut self, rect: Rect, text: String, size: f32, color: u32) {
        self.layers.push(Layer {
            rect,
            color,
            radius: 0.,
            border: None,
            text: Some((text, size)),
        });
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Action> {
        self.hits
            .iter()
            .find(|(r, _)| r.contains(x, y))
            .map(|(_, a)| a.clone())
    }
}

pub struct Model {
    pub session: SessionId,
    pub state: DictationStateSnapshot,
    pub transcript: String,
    pub receipt: Option<String>,
    pub catalog: Catalog,
    pub style: CapsuleStyle,
    pub dark: bool,
    font: f32,
    show_transcript: bool,
    phase_start: Instant,
    born: Instant,
    level: f32,
    last_tick: Instant,
    pending: Option<Action>,
    retry: Arc<std::sync::atomic::AtomicBool>,
    page: Option<usize>,
    choices: Vec<(String, Action)>,
    badge: String,
}

pub fn terminal(phase: Phase) -> bool {
    matches!(phase, Phase::Cancelled | Phase::Completed | Phase::Failed)
}

fn processing(phase: Phase) -> bool {
    matches!(
        phase,
        Phase::Transcribing | Phase::Polishing | Phase::Inserting
    )
}

pub fn capsule_state(
    snapshot: openless_core::BackendSnapshot,
    current: Option<SessionId>,
) -> DictationStateSnapshot {
    let capture = snapshot.dictation;
    // A new recording takes the foreground just as it does on a live state event.
    if matches!(capture.phase, Phase::Starting | Phase::Recording)
        || (capture.phase != Phase::Idle && capture.session_id == current)
    {
        return capture;
    }
    // Core releases the capture slot at submission. Jobs are oldest first; keep
    // the visible job, or recover the newest live one if capture is idle.
    let mut latest = None;
    for job in snapshot.processing_dictations.into_iter().rev() {
        if job.session_id.is_some() && job.session_id == current {
            return job;
        }
        if latest.is_none() && job.session_id.is_some() && processing(job.phase) {
            latest = Some(job);
        }
    }
    if capture.phase == Phase::Idle {
        latest.unwrap_or(capture)
    } else {
        capture
    }
}

impl Model {
    pub fn new(session: SessionId, catalog: Catalog) -> Self {
        let now = Instant::now();
        Self {
            session,
            catalog,
            state: Default::default(),
            transcript: String::new(),
            receipt: None,
            style: CapsuleStyle::Classic,
            dark: false,
            font: 14.,
            show_transcript: false,
            phase_start: now,
            born: now,
            last_tick: now,
            level: 0.,
            pending: None,
            retry: Arc::default(),
            page: None,
            choices: Vec::new(),
            badge: String::new(),
        }
    }

    // Elapsed time and late audio samples cannot change a terminal receipt.
    pub fn needs_repaint(&self, next: &DictationStateSnapshot, prefs: &UserPreferences) -> bool {
        !terminal(next.phase)
            || self.state.phase != next.phase
            || self.style != prefs.capsule_style
            || (next.phase == Phase::Failed && self.state.message != next.message)
    }

    pub fn update(
        &mut self,
        state: DictationStateSnapshot,
        prefs: &UserPreferences,
        core: &OpenLessBackend,
    ) {
        if self.state.phase != state.phase {
            if !processing(self.state.phase) || !processing(state.phase) {
                self.phase_start = Instant::now();
            }
            self.page = None;
        }
        self.style = prefs.capsule_style;
        self.font = prefs.capsule_transcript_font_size.clamp(12, 20) as f32;
        self.show_transcript = prefs.capsule_transcript_enabled;
        if self.state.translation_active != state.translation_active
            || self.state.skip_auto_style != state.skip_auto_style
            || self.state.style_pack_id != state.style_pack_id
            || self.state.phase != state.phase
            || self.state.recording_ready != state.recording_ready
        {
            self.page = None;
            self.sync_badge(core, &state);
        }
        self.state = state;
    }

    fn sync_badge(&mut self, core: &OpenLessBackend, state: &DictationStateSnapshot) {
        self.badge.clear();
        self.choices.clear();
        if state.phase != Phase::Recording {
            return;
        }
        if state.translation_active {
            if let Some(target) = core
                .dictation_translation_target()
                .filter(|t| t.session_id == self.session)
            {
                self.badge = format!(
                    "{} {}",
                    self.catalog.text("capsule.translateTo"),
                    target.target_language
                );
                if target.mutable {
                    let mut languages = target.working_languages;
                    languages.extend(core.get_preferences().translation_target_languages);
                    for language in languages {
                        if !language.is_empty()
                            && !self.choices.iter().any(|(name, _)| *name == language)
                        {
                            self.choices
                                .push((language.clone(), Action::Language(language)));
                        }
                    }
                }
            }
        } else if state.skip_auto_style {
            self.badge = state.style_pack_name.clone().unwrap_or_default();
            if let Some((target, _, true)) = core.dictation_style_target_with_epoch()
                && target.mutable
                && target.session_id == self.session
            {
                for style in target.available_styles {
                    self.choices.push((style.name, Action::Style(style.id)));
                }
            }
        }
    }

    fn exit_after(&self) -> Duration {
        Duration::from_millis(if self.state.phase == Phase::Failed {
            3000
        } else {
            1150
        })
    }

    #[cfg(target_os = "linux")]
    pub fn expired(&self) -> bool {
        terminal(self.state.phase) && self.phase_start.elapsed() >= self.exit_after()
    }

    pub fn next_frame_delay(&self) -> Option<Duration> {
        self.frame_delay_at(Instant::now())
    }

    fn frame_delay_at(&self, now: Instant) -> Option<Duration> {
        let phase = self.state.phase;
        let elapsed = now.saturating_duration_since(self.phase_start);
        if phase == Phase::Idle || (terminal(phase) && elapsed >= self.exit_after()) {
            return None;
        }
        if now.saturating_duration_since(self.born) < ENTER
            || elapsed < MORPH
            || !terminal(phase)
            || (phase == Phase::Completed && elapsed < COMPLETE_WAVE)
        {
            return Some(Duration::ZERO);
        }
        Some(self.exit_after().saturating_sub(EXIT_FADE + elapsed))
    }

    pub fn click(&mut self, action: Action, core: Arc<OpenLessBackend>, sender: Sender<Message>) {
        let id = self.session;
        match action {
            Action::Picker => self.page = self.page.is_none().then_some(0),
            Action::Page(page) => self.page = Some(page),
            Action::Language(_) | Action::Style(_) => {
                self.page = None;
                let result = match action {
                    Action::Language(language) => core
                        .select_dictation_translation_target(id, language)
                        .map(|_| ()),
                    Action::Style(style_pack_id) => core
                        .update_dictation_style(
                            id,
                            DictationStyleSelection::StylePack { style_pack_id },
                        )
                        .map(|_| ()),
                    _ => unreachable!(),
                };
                if let Err(error) = result {
                    let _ = sender.try_send(Message::Failure(error.to_string()));
                }
                self.sync_badge(&core, &self.state.clone());
            }
            Action::Cancel | Action::Confirm => {
                if terminal(self.state.phase)
                    || self.pending == Some(Action::Cancel)
                    || (action == Action::Confirm
                        && (self.pending.is_some() || self.state.phase != Phase::Recording))
                {
                    return;
                }
                self.page = None;
                if core.snapshot().dictation.session_id == Some(id)
                    && core.dictation_output_target()
                        == Some(openless_core::DictationOutputTarget::VoiceEdit)
                {
                    crate::platform_voice_edit::recording_action(id, action == Action::Cancel);
                    return;
                }
                self.pending = Some(action.clone());
                self.retry = Arc::default();
                let retry = self.retry.clone();
                // Never resolve a stale click to the newest session or perform a second paste.
                tokio::spawn(async move {
                    let result = if action == Action::Cancel {
                        core.cancel_dictation(Some(id)).await
                    } else {
                        core.stop_dictation_session(id).await.map(|_| ())
                    };
                    if let Err(error) = result
                        && core.snapshot().dictation.session_id == Some(id)
                    {
                        retry.store(true, std::sync::atomic::Ordering::Release);
                        let _ = sender.send(Message::Failure(error.to_string())).await;
                        let _ = sender.send(Message::Resync).await;
                    }
                });
            }
        }
    }

    pub fn draw(&mut self, pointer: Option<(f32, f32)>) -> Scene {
        if self.retry.swap(false, std::sync::atomic::Ordering::AcqRel) {
            self.pending = None;
        }
        let mut scene = Scene::default();
        let phase = self.state.phase;
        let time = self.born.elapsed().as_secs_f32();
        let elapsed = self.phase_start.elapsed().as_secs_f32();
        let delta = self.last_tick.elapsed().as_secs_f32().min(0.05);
        self.last_tick = Instant::now();
        let level = ((self.state.level - 0.008) / 0.32).clamp(0., 1.);
        let speed = if level > self.level {
            1. / 0.035
        } else {
            1. / 0.090
        };
        self.level += (level - self.level) * (1. - (-speed * delta).exp());
        let warming =
            phase == Phase::Starting || phase == Phase::Recording && !self.state.recording_ready;
        let recording = phase == Phase::Recording && !warming && self.pending.is_none();
        let siri = self.style == CapsuleStyle::Siri;
        let typeless = self.style == CapsuleStyle::Typeless;
        let palette = match self.style {
            CapsuleStyle::Classic if self.dark => &DARK,
            CapsuleStyle::Classic => &LIGHT,
            CapsuleStyle::Typeless => &TYPELESS,
            CapsuleStyle::Siri => &SIRI,
        };
        let label = if warming || recording {
            String::new()
        } else if phase == Phase::Cancelled || self.pending == Some(Action::Cancel) {
            self.catalog.text("capsule.cancelled")
        } else if phase == Phase::Failed {
            match self.state.message.as_deref() {
                Some("empty_transcript")
                | Some("transcription provider returned an empty transcript") => {
                    self.catalog.text("capsule.emptyTranscript")
                }
                Some("input_target_changed") => self.catalog.text("history.insertFailed"),
                Some("CredentialMissing") => self.catalog.text("settings.providers.apiKeyMissing"),
                Some("PermissionDenied") => format!(
                    "{} · {}",
                    self.catalog.text("settings.permissions.micLabel"),
                    self.catalog.text("settings.permissions.denied")
                ),
                Some("Timeout") => self.catalog.text("settings.providers.requestTimeout"),
                Some("Network") => self.catalog.text("common.networkError"),
                Some(msg) if !msg.trim().is_empty() => msg.to_owned(),
                _ => self.catalog.text("capsule.error"),
            }
        } else if phase == Phase::Completed {
            self.receipt.clone().unwrap_or_else(|| "✓".into())
        } else if elapsed > 4.2 && processing(phase) {
            self.catalog.text("capsule.slowConnection")
        } else if self.state.translation_active {
            self.catalog.text("capsule.translating")
        } else {
            self.catalog.text("capsule.thinking")
        };
        let target = if warming {
            68.
        } else if siri && recording {
            146.
        } else if typeless && recording {
            232. * 0.447
        } else if phase == Phase::Failed && self.style == CapsuleStyle::Classic {
            let max = if label == self.catalog.text("capsule.emptyTranscript") {
                444.
            } else {
                300.
            };
            (text_width(&label, 12.) + 28.).clamp(116., max)
        } else {
            (text_width(&label, 13.) + 30.).clamp(116., 440.)
        };
        let width =
            68. + (target - 68.) * (1. - (1. - elapsed / MORPH.as_secs_f32()).max(0.).powi(3));
        let height = if siri {
            44.
        } else if typeless {
            64. * 0.447
        } else {
            32.
        };
        let pill = Rect::centered(CENTER, BASE, width, height);
        let foreground = palette.ink;
        scene.panel(pill, height * 0.5, palette.fill, palette.border);
        if warming || recording {
            if siri {
                for index in 0..39 {
                    let x = index as f32 - 19.;
                    let envelope = (1. - (x / 20.).powi(2)).sqrt();
                    for (offset, color) in [(0., 0x52e7ffd0), (2., 0xbe67ffb0), (4., 0xff6eb9c0)] {
                        let amp = envelope * (3. + 10. * self.level.sqrt());
                        let y = (time * 5. + offset + x * 0.18).sin() * amp;
                        scene.fill(
                            Rect::centered(
                                CENTER + x * (width - 56.) / 40.,
                                BASE + y,
                                2.6,
                                3. + amp * 0.45,
                            ),
                            1.3,
                            color,
                        );
                    }
                }
            } else {
                let amplitude = if warming { 0. } else { self.level.powf(0.6) };
                let bar = if typeless { 3. * 0.447 } else { 1.5 };
                let pitch = if typeless { 6. * 0.447 } else { 3.5 };
                for (index, weight) in ENVELOPE.into_iter().enumerate() {
                    let x = index as f32 - 5.;
                    let ripple = 0.86 + 0.14 * (time / 0.085 + index as f32 * 0.8).sin();
                    let h = 1.5 + 14.5 * amplitude * weight * ripple;
                    scene.fill(
                        Rect::centered(CENTER + x * pitch, BASE, bar, h),
                        bar * 0.5,
                        palette.waveform,
                    );
                }
            }
            let controls_width = if typeless { 96. } else { 105. };
            if recording && width >= controls_width {
                for (side, action, icon) in [(-1., Action::Cancel, "×"), (1., Action::Confirm, "✓")]
                {
                    let size = if typeless { 46. * 0.447 } else { 24. };
                    let x = CENTER + side * (width * 0.5 - 4. - size * 0.5);
                    let hit = Rect::centered(x, BASE, size, size);
                    let hover = pointer.is_some_and(|(x, y)| hit.contains(x, y)) as usize;
                    let (color, ink) = if side > 0. {
                        (palette.confirm[hover], palette.confirm_ink)
                    } else {
                        (palette.cancel[hover], palette.cancel_ink)
                    };
                    scene.fill(hit, size * 0.5, color);
                    scene.label(hit, icon.into(), if side > 0. { 17. } else { 15. }, ink);
                    scene.hits.push((hit, action));
                }
            }
        } else {
            if processing(phase) || phase == Phase::Completed && elapsed < 0.4 {
                let progress = if phase == Phase::Completed {
                    1.
                } else {
                    0.93 * (1. - (1. - elapsed / 4.2).max(0.).powi(3))
                };
                let wave = if phase == Phase::Completed {
                    opacity(palette.wave, ((0.4 - elapsed) / 0.22).clamp(0., 1.))
                } else {
                    palette.wave
                };
                for line in 0..height as usize {
                    let y = line as f32 + 0.5;
                    let radius = height * 0.5;
                    let inset = radius - (radius * radius - (y - radius).powi(2)).sqrt();
                    let end =
                        (progress * width + 3. * (time * 4. + y * 0.21).sin()).min(width - inset);
                    if end > inset {
                        scene.fill(
                            Rect {
                                x: pill.x + inset,
                                y: pill.y + y - 0.5,
                                w: end - inset,
                                h: 1.,
                            },
                            0.,
                            wave,
                        );
                    }
                }
            }
            if !terminal(phase) && self.pending != Some(Action::Cancel) {
                scene.hits.push((pill, Action::Cancel));
            }
            if processing(phase) && elapsed < 4.2 && self.pending != Some(Action::Cancel) {
                let mut left = CENTER - text_width(&label, 12.) * 0.5;
                let last = label.chars().count().saturating_sub(1).max(1) as f32;
                for (i, ch) in label.chars().enumerate() {
                    let cell = if ch.is_ascii() { 7.56 } else { 12. };
                    let delay = 0.04 + (i as f32 / last).powf(1.55) * 0.96;
                    let pulse =
                        (1. - ((elapsed - delay).rem_euclid(1.8) - 0.2).abs() / 0.2).max(0.);
                    let rect = Rect::centered(left + cell * 0.5, BASE - pulse, cell + 5., height);
                    scene.label(rect, ch.to_string(), 12. + pulse * 2., foreground);
                    left += cell;
                }
            } else {
                let color = if phase == Phase::Failed {
                    palette.error
                } else {
                    foreground
                };
                scene.label(pill, label, 12., color);
            }
        }
        if recording && !self.badge.is_empty() {
            let badge = Rect::centered(
                CENTER,
                BASE - 46.,
                (text_width(&self.badge, 12.) + 34.).clamp(78., 300.),
                28.,
            );
            scene.panel(
                badge,
                8.,
                palette.fill,
                palette.border.map(|(_, ink)| (0.5, ink)),
            );
            let selectable = !self.choices.is_empty();
            scene.label(
                badge,
                format!("{}{}", self.badge, if selectable { " ⌄" } else { "" }),
                11.,
                palette.ink,
            );
            if selectable {
                scene.hits.push((badge, Action::Picker));
            }
        }
        if let Some(page) = self.page.filter(|_| recording) {
            let start = page * 4;
            let entries = self.choices.iter().skip(start).take(4);
            let mut y = BASE - 77.;
            for (name, action) in entries {
                let row = Rect::centered(CENTER, y, 204., 26.);
                let hover = pointer.is_some_and(|(x, y)| row.contains(x, y)) as usize;
                scene.fill(row, 5., palette.row[hover]);
                scene.label(row, name.clone(), 13., palette.row_ink);
                scene.hits.push((row, action.clone()));
                y -= 27.;
            }
            for (x, destination, icon) in [
                (-119., page.checked_sub(1), "‹"),
                (
                    119.,
                    (start + 4 < self.choices.len()).then_some(page + 1),
                    "›",
                ),
            ] {
                if let Some(destination) = destination {
                    let rect = Rect::centered(CENTER + x, BASE - 77., 26., 26.);
                    let hover = pointer.is_some_and(|(x, y)| rect.contains(x, y)) as usize;
                    scene.fill(rect, 13., palette.row[hover]);
                    scene.label(rect, icon.into(), 18., palette.ink);
                    scene.hits.push((rect, Action::Page(destination)));
                }
            }
        } else if self.show_transcript && !terminal(phase) && !self.transcript.trim().is_empty() {
            let y = if recording && !self.badge.is_empty() {
                BASE - 86.
            } else {
                BASE - 51.
            };
            let text = self.transcript.trim().replace(['\r', '\n'], " ");
            let mut pixels = 0.;
            let mut offset = text.len();
            for (index, ch) in text.char_indices().rev() {
                pixels += if ch.is_ascii() {
                    self.font * 0.63
                } else {
                    self.font
                };
                if pixels > 398. {
                    break;
                }
                offset = index;
            }
            let tail = format!("{}{}", if offset > 0 { "…" } else { "" }, &text[offset..]);
            let rect = Rect::centered(
                CENTER,
                y,
                (text_width(&tail, self.font) + 30.).min(448.),
                self.font + 17.,
            );
            scene.panel(rect, 12., 0x171a23ee, None);
            scene.label(rect, tail, self.font, WHITE);
        }
        let presence = if terminal(phase) {
            ((self.exit_after().as_secs_f32() - elapsed) / EXIT_FADE.as_secs_f32()).clamp(0., 1.)
        } else {
            (time / ENTER.as_secs_f32()).min(1.)
        };
        if presence < 1. {
            for layer in &mut scene.layers {
                layer.color = opacity(layer.color, presence);
                if let Some((_, color)) = &mut layer.border {
                    *color = opacity(*color, presence);
                }
            }
        }
        scene
    }
}

fn text_width(text: &str, size: f32) -> f32 {
    text.chars()
        .map(|ch| if ch.is_ascii() { size * 0.63 } else { size })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipts_sleep_until_fade_and_then_expire() {
        let mut model = Model::new(SessionId::new(), Catalog::new("en"));
        for (phase, settled, fade) in [
            (Phase::Completed, 450, 970),
            (Phase::Cancelled, 250, 970),
            (Phase::Failed, 250, 2820),
        ] {
            model.state.phase = phase;
            let delay = |ms| model.frame_delay_at(model.phase_start + Duration::from_millis(ms));
            assert_eq!(delay(settled - 1), Some(Duration::ZERO));
            assert_eq!(delay(settled), Some(Duration::from_millis(fade - settled)));
            assert_eq!(delay(fade - 1), Some(Duration::from_millis(1)));
            assert_eq!(delay(fade), Some(Duration::ZERO));
            assert_eq!(delay(fade + 179), Some(Duration::ZERO));
            assert_eq!(delay(fade + 180), None);
        }
        for phase in [Phase::Starting, Phase::Recording, Phase::Polishing] {
            model.state.phase = phase;
            assert_eq!(
                model.frame_delay_at(model.born + Duration::from_secs(5)),
                Some(Duration::ZERO)
            );
        }
    }

    #[test]
    fn late_audio_does_not_wake_a_receipt_but_visible_changes_do() {
        let mut model = Model::new(SessionId::new(), Catalog::new("en"));
        model.state.phase = Phase::Failed;
        let mut prefs = UserPreferences::default();
        let mut next = model.state.clone();
        next.level = 0.7;
        next.elapsed_ms = 500;
        assert!(!model.needs_repaint(&next, &prefs));
        next.message = Some("Connection failed".into());
        assert!(model.needs_repaint(&next, &prefs));
        prefs.capsule_style = CapsuleStyle::Siri;
        assert!(model.needs_repaint(&model.state, &prefs));
    }

    #[test]
    fn classic_bars_and_button_hover_follow_live_theme_changes() {
        let mut model = Model::new(SessionId::new(), Catalog::new("en"));
        model.born -= Duration::from_secs(1);
        model.phase_start = model.born;
        model.state.phase = Phase::Recording;
        model.state.recording_ready = true;
        for (dark, fill, edge, ink, hover) in [
            (false, 0xffffffeb, 0x4f5b733d, 0x1d4ed8ff, 0x66748b2e),
            (true, 0x202734eb, 0xdae7ff42, 0xa7c7ffff, 0xe1ebff2e),
        ] {
            model.dark = dark;
            let scene = model.draw(Some((CENTER - 42., BASE)));
            let pill = scene
                .layers
                .iter()
                .find(|layer| layer.border.is_some())
                .unwrap();
            assert_eq!((pill.color, pill.border), (fill, Some((1., edge))));
            let bars: Vec<_> = scene.layers.iter().filter(|l| l.rect.w == 1.5).collect();
            assert_eq!(bars.len(), 11);
            for (i, bar) in bars.iter().enumerate() {
                assert_eq!(bar.color, ink);
                assert_eq!(bar.radius, 0.75);
                assert_eq!(bar.rect.x + 0.75, CENTER + (i as f32 - 5.) * 3.5);
            }
            assert!(scene.layers.iter().any(|layer| layer.color == hover));
            assert_eq!(scene.hit(CENTER - 42., BASE), Some(Action::Cancel));
        }
        model.style = CapsuleStyle::Typeless;
        let scene = model.draw(None);
        assert!(
            scene
                .layers
                .iter()
                .any(|layer| layer.color == 0x18181bff && layer.border == Some((0.5, 0x52525bff)))
        );
        assert_eq!(scene.layers.iter().filter(|l| l.color == WHITE).count(), 11);
    }

    #[test]
    fn reconcile_overlapping_submissions_and_new_capture() {
        let job = |phase| DictationStateSnapshot {
            session_id: Some(SessionId::new()),
            phase,
            ..Default::default()
        };
        let first = job(Phase::Polishing);
        let second = job(Phase::Transcribing);
        let mut snapshot = openless_core::BackendSnapshot {
            processing_dictations: vec![first.clone(), second.clone(), job(Phase::Cancelled)],
            ..Default::default()
        };
        assert_eq!(capsule_state(snapshot.clone(), first.session_id), first);
        assert_eq!(capsule_state(snapshot.clone(), None), second);
        snapshot.dictation = job(Phase::Inserting);
        assert_eq!(capsule_state(snapshot.clone(), first.session_id), first);
        snapshot.dictation = job(Phase::Recording);
        assert_eq!(
            capsule_state(snapshot.clone(), first.session_id),
            snapshot.dictation
        );
    }
}
