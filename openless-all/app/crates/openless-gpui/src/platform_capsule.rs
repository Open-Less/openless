//! One layout and interaction model for the native capsule surfaces. Coordinates are logical pixels.
//! Matches React `OpenLessCapsule.tsx`, `LiveTranscriptPill.tsx`, `CapsuleStyles.css`,
//! `OpenLessCapsule.css`, `capsuleLayout.ts`, and `insertTextAnimation.ts`.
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
const WHITE: u32 = 0xffffffff;
const ENVELOPE: [f32; 11] = [
    0.22, 0.34, 0.48, 0.65, 0.82, 1., 0.82, 0.65, 0.48, 0.34, 0.22,
];
const ENTER: Duration = Duration::from_millis(220);
const MORPH: Duration = Duration::from_millis(260);
const COMPLETE_WAVE: Duration = Duration::from_millis(450);
const EXIT_FADE: Duration = Duration::from_millis(160);

// LiveTranscriptPill motion & layout constants synced with `insertTextAnimation.ts` + `CapsuleStyles.css`.
const TRANSCRIPT_HEIGHT: f32 = 40.0;
const TRANSCRIPT_PAD_X: f32 = 18.0;
const TRANSCRIPT_MIN_WIDTH: f32 = 72.0;
const TRANSCRIPT_MAX_WIDTH: f32 = 444.0;
const TRANSCRIPT_BORN_Y: f32 = 7.0;
const TRANSCRIPT_BORN_FADE_S: f32 = 0.22;
const TRANSCRIPT_BORN_STAGGER_S: f32 = 0.008;
const TRANSCRIPT_MAX_STAGGER_S: f32 = 0.096;
const CLASSIC_RAIL_GAP: f32 = 24.0;
const SIRI_RAIL_GAP: f32 = 8.0;

// Colors are straight-alpha RGBA. Button/row pairs are [rest, hover].
struct Palette {
    fill: u32,
    border: Option<(f32, u32)>,
    highlight: u32,
    ink: u32,
    shimmer_peak: u32,
    waveform: u32,
    cancel: [u32; 2],
    cancel_ink: u32,
    confirm: [u32; 2],
    confirm_ink: u32,
    error: u32,
    wave: u32,
    wave_edge: u32,
    wave_bubble: u32,
    satellite_fill: u32,
    satellite_border: u32,
    satellite_ink: u32,
    transcript_fill: u32,
    transcript_border: u32,
    transcript_ink: u32,
    row: [u32; 2],
    row_ink: u32,
}

const LIGHT: Palette = Palette {
    fill: 0xffffffeb,
    border: Some((1., 0x4f5b733d)),
    highlight: 0xffffffe0,
    ink: 0x1d4ed8ff,
    shimmer_peak: 0x2563ebff,
    waveform: 0x1d4ed8ff,
    cancel: [0x66748b1a, 0x66748b2e],
    cancel_ink: 0x525d6eff,
    confirm: [0x2563ebff, 0x1d4ed8ff],
    confirm_ink: WHITE,
    error: 0xc92d36ff,
    wave: 0x3b82f624,
    wave_edge: 0xffffffb8,
    wave_bubble: 0xffffff94,
    satellite_fill: 0xe6ebf3eb,
    satellite_border: 0x4f5b7338,
    satellite_ink: 0x475569ff,
    transcript_fill: 0xfafafaf5,
    transcript_border: 0x0000001a,
    transcript_ink: 0x18181bff,
    row: [WHITE, 0xe5efffff],
    row_ink: 0x222938ff,
};

const DARK: Palette = Palette {
    fill: 0x202734eb,
    border: Some((1., 0xdae7ff42)),
    highlight: 0xebf4ff26,
    ink: 0xa7c7ffff,
    shimmer_peak: WHITE,
    waveform: 0xa7c7ffff,
    cancel: [0xe1ebff1a, 0xe1ebff2e],
    cancel_ink: 0xe2eaf7ff,
    confirm: [0x3979f3ff, 0x528effff],
    confirm_ink: WHITE,
    error: 0xff9b99ff,
    wave: 0x60a5fa2e,
    wave_edge: 0xdbeafe85,
    wave_bubble: 0xdbeafe6b,
    satellite_fill: 0x141922e6,
    satellite_border: 0xdae7ff2e,
    satellite_ink: 0x94a3b8ff,
    transcript_fill: 0x1b222cf5,
    transcript_border: 0xe2e8f01f,
    transcript_ink: 0xf4f7fbff,
    row: [0x202734f5, 0x313d54ff],
    row_ink: 0xf1f5f9ff,
};

const TYPELESS: Palette = Palette {
    fill: 0x18181bff,
    border: Some((0.5, 0x52525bff)),
    highlight: 0xffffff0d,
    ink: 0xfafafaff,
    shimmer_peak: WHITE,
    waveform: WHITE,
    cancel: [0x3f3f46ff, 0x52525bff],
    cancel_ink: 0xfafafaff,
    confirm: [0xfafafaff, 0xfafafad9],
    confirm_ink: 0x18181bff,
    transcript_fill: 0x18181bff,
    transcript_border: 0x52525bff,
    transcript_ink: 0xfafafaff,
    ..DARK
};

const SIRI: Palette = Palette {
    fill: 0x101221fa,
    border: None,
    ink: WHITE,
    shimmer_peak: WHITE,
    cancel: [0x8a9cb630, 0x8a9cb661],
    cancel_ink: WHITE,
    confirm: [0x3578ffff, 0x225de0ff],
    wave: 0x408aff22,
    ..DARK
};

fn opacity(color: u32, factor: f32) -> u32 {
    (color & 0xffffff00) | (((color & 255) as f32 * factor.clamp(0., 1.)).round() as u32)
}

fn lerp_color(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0., 1.);
    let mix = |shift: u32| -> u32 {
        let ca = ((a >> shift) & 0xff) as f32;
        let cb = ((b >> shift) & 0xff) as f32;
        (ca + (cb - ca) * t).round().clamp(0., 255.) as u32
    };
    (mix(24) << 24) | (mix(16) << 16) | (mix(8) << 8) | mix(0)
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
    CancelJob(SessionId),
}

pub struct Layer {
    pub rect: Rect,
    pub color: u32,
    pub radius: f32,
    pub border: Option<(f32, u32)>,
    pub text: Option<(String, f32)>,
    pub icon: Option<(&'static str, f32)>,
    pub clip: Option<Rect>,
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
            icon: None,
            clip: None,
        });
    }

    fn panel(&mut self, rect: Rect, radius: f32, color: u32, border: Option<(f32, u32)>) {
        for (inset, alpha) in [(6., 0x0a16360a), (3.5, 0x0a163612), (1.5, 0x0a163616)] {
            let shadow = Rect {
                x: rect.x - inset,
                y: rect.y + 3. - inset * 0.5,
                w: rect.w + inset * 2.,
                h: rect.h + inset * 2.,
            };
            self.fill(shadow, radius + inset, alpha);
        }
        self.layers.push(Layer {
            rect,
            radius,
            color,
            border,
            text: None,
            icon: None,
            clip: None,
        });
    }

    fn label(&mut self, rect: Rect, text: String, size: f32, color: u32) {
        self.layers.push(Layer {
            rect,
            color,
            radius: 0.,
            border: None,
            text: Some((text, size)),
            icon: None,
            clip: None,
        });
    }

    fn label_clipped(&mut self, rect: Rect, clip: Rect, text: String, size: f32, color: u32) {
        self.layers.push(Layer {
            rect,
            color,
            radius: 0.,
            border: None,
            text: Some((text, size)),
            icon: None,
            clip: Some(clip),
        });
    }

    fn icon_glyph(
        &mut self,
        rect: Rect,
        icon_name: &'static str,
        icon_size: f32,
        fallback: &str,
        fallback_size: f32,
        color: u32,
    ) {
        self.layers.push(Layer {
            rect,
            color,
            radius: 0.,
            border: None,
            text: Some((fallback.into(), fallback_size)),
            icon: Some((icon_name, icon_size)),
            clip: None,
        });
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Action> {
        self.hits
            .iter()
            .find(|(r, _)| r.contains(x, y))
            .map(|(_, a)| a.clone())
    }
}

#[derive(Clone)]
struct TranscriptGlyph {
    ch: char,
    born_at: Instant,
}

pub struct Model {
    pub session: SessionId,
    pub state: DictationStateSnapshot,
    pub transcript: String,
    pub receipt: Option<String>,
    pub catalog: Catalog,
    pub style: CapsuleStyle,
    pub dark: bool,
    /// Optional concurrent background dictation job (`session_id`, `translation_active`, `total_count`).
    pub background_job: Option<(SessionId, bool, usize)>,
    pub reference_count: usize,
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
    // LiveTranscriptPill spring state
    last_transcript: String,
    glyphs: Vec<TranscriptGlyph>,
    transcript_width: f32,
    transcript_width_vel: f32,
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

/// Official macOS/Windows logical gap between the capsule window bottom and the work-area edge.
/// Synced with `capsule_bottom_gap` in `openless-all/macos/src-tauri/src/lib.rs:3146`.
pub fn bottom_gap(style: CapsuleStyle) -> f32 {
    match style {
        CapsuleStyle::Typeless => 0.0,
        _ => 12.0,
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
            background_job: None,
            reference_count: 0,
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
            last_transcript: String::new(),
            glyphs: Vec::new(),
            transcript_width: TRANSCRIPT_MIN_WIDTH,
            transcript_width_vel: 0.,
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
        // Sync concurrent background jobs for `ol-processing-satellite`.
        let snap = core.snapshot();
        let bg: Vec<_> = snap
            .processing_dictations
            .into_iter()
            .filter(|j| j.session_id.is_some() && j.session_id != Some(self.session) && processing(j.phase))
            .collect();
        self.background_job = bg
            .first()
            .and_then(|j| j.session_id.map(|id| (id, j.translation_active, bg.len())));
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
        } else if state.skip_auto_style || core.get_preferences().skip_auto_style_picker_enabled {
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
            Action::CancelJob(job_id) => {
                tokio::spawn(async move {
                    let _ = core.cancel_dictation(Some(job_id)).await;
                });
            }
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

    fn sync_transcript_glyphs(&mut self, clean: &str, now: Instant) {
        if clean == self.last_transcript {
            return;
        }
        let next_chars: Vec<char> = clean.chars().collect();
        let prev_len = self.glyphs.len();
        let mut prefix = 0;
        while prefix < prev_len && prefix < next_chars.len() && self.glyphs[prefix].ch == next_chars[prefix] {
            prefix += 1;
        }
        let mut suffix = 0;
        while suffix < prev_len - prefix
            && suffix < next_chars.len() - prefix
            && self.glyphs[prev_len - 1 - suffix].ch == next_chars[next_chars.len() - 1 - suffix]
        {
            suffix += 1;
        }
        let mut rebuilt = Vec::with_capacity(next_chars.len());
        rebuilt.extend(self.glyphs[..prefix].iter().cloned());
        let born_range = prefix..next_chars.len() - suffix;
        for (i, ch) in next_chars[born_range].iter().copied().enumerate() {
            let stagger = (i as f32 * TRANSCRIPT_BORN_STAGGER_S).min(TRANSCRIPT_MAX_STAGGER_S);
            rebuilt.push(TranscriptGlyph {
                ch,
                born_at: now + Duration::from_secs_f32(stagger),
            });
        }
        if suffix > 0 {
            rebuilt.extend(self.glyphs[prev_len - suffix..].iter().cloned());
        }
        self.glyphs = rebuilt;
        self.last_transcript = clean.to_owned();
    }

    pub fn draw(&mut self, pointer: Option<(f32, f32)>) -> Scene {
        if self.retry.swap(false, std::sync::atomic::Ordering::AcqRel) {
            self.pending = None;
        }
        let now = Instant::now();
        let mut scene = Scene::default();
        let phase = self.state.phase;
        let time = now.saturating_duration_since(self.born).as_secs_f32();
        let elapsed = now.saturating_duration_since(self.phase_start).as_secs_f32();
        let delta = now.saturating_duration_since(self.last_tick).as_secs_f32().min(0.05);
        self.last_tick = now;

        let level = ((self.state.level - 0.008) / 0.32).clamp(0., 1.);
        let speed = if level > self.level { 1. / 0.035 } else { 1. / 0.090 };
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
        // Classic & Siri use `tone="frost"` matching current light/dark theme; Typeless uses dark.
        let frost_palette = if typeless {
            &TYPELESS
        } else if self.dark {
            &DARK
        } else {
            &LIGHT
        };

        let height = if siri {
            44.
        } else if typeless {
            64. * 0.447
        } else {
            32.
        };
        // Exact vertical anchor inside the 224px canvas matching `capsuleLayout.ts`:
        // Classic has `bottomInset = 16px` + `pillHeight = 32px` -> center = HEIGHT - 32.
        // Typeless hugs the bottom edge (`bottom_gap = 0`, `bottomInset = 0`).
        let base_y = if typeless {
            HEIGHT as f32 - height * 0.5
        } else if siri {
            HEIGHT as f32 - 36.
        } else {
            HEIGHT as f32 - 16. - height * 0.5
        };

        // Spring presence & gentle vertical entrance/exit shift matching `useCapsulePresence`.
        let (presence, y_shift) = if terminal(phase) {
            let rem = (self.exit_after().as_secs_f32() - elapsed) / EXIT_FADE.as_secs_f32();
            let p = rem.clamp(0., 1.);
            (p, -3.0 * (1.0 - p))
        } else {
            let p = (time / ENTER.as_secs_f32()).clamp(0., 1.);
            // Ease-out soft spring
            let eased = 1.0 - (1.0 - p).powi(3);
            (eased, -3.0 * (1.0 - eased))
        };
        let pill_cy = base_y + y_shift;

        // 1. Background processing satellite (`ol-processing-satellite`) behind main pill.
        if let Some((job_id, job_translation, job_count)) = self.background_job
            && (recording || processing(phase))
        {
            let sat_label = if job_translation {
                self.catalog.text("capsule.translating")
            } else {
                self.catalog.text("capsule.transcribing")
            };
            let full_sat = if job_count > 1 {
                format!("{sat_label} · {job_count}")
            } else {
                sat_label
            };
            let sat_w = (text_width(&full_sat, 10.) + 20.).clamp(60., 104.);
            let sat_rect = Rect::centered(CENTER, pill_cy - height * 0.5 - 9., sat_w, 22.);
            scene.fill(sat_rect, 11., palette.satellite_fill);
            scene.layers.push(Layer {
                rect: sat_rect,
                radius: 11.,
                color: palette.satellite_fill,
                border: Some((1., palette.satellite_border)),
                text: None,
                icon: None,
                clip: None,
            });
            scene.label(sat_rect, full_sat, 10., palette.satellite_ink);
            scene.hits.push((sat_rect, Action::CancelJob(job_id)));
        }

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
                Some(msg) if !msg.trim().is_empty() => {
                    crate::app_service::format_error_notice(msg, &self.catalog).title
                }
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
        } else if self.style == CapsuleStyle::Classic && (recording || processing(phase)) {
            116.
        } else {
            (text_width(&label, 12.5) + 30.).clamp(116., 440.)
        };
        let morph_t = (elapsed / MORPH.as_secs_f32()).clamp(0., 1.);
        let width = 68. + (target - 68.) * (1. - (1. - morph_t).powi(3));

        let pill = Rect::centered(CENTER, pill_cy, width, height);
        let foreground = palette.ink;
        scene.panel(pill, height * 0.5, palette.fill, palette.border);

        // Subtle top highlight inset line matching `box-shadow: inset 0 1px 0 var(--ol-pill-highlight)`.
        if self.style == CapsuleStyle::Classic && width > height + 8. {
            scene.fill(
                Rect {
                    x: pill.x + height * 0.5,
                    y: pill.y + 1.0,
                    w: width - height,
                    h: 1.0,
                },
                0.5,
                opacity(palette.highlight, 0.55),
            );
        }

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
                                pill_cy + y,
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
                        Rect::centered(CENTER + x * pitch, pill_cy, bar, h),
                        bar * 0.5,
                        palette.waveform,
                    );
                }
            }
            let controls_width = if typeless { 96. } else { 105. };
            if recording && width >= controls_width {
                for (side, action, icon_name, fallback, icon_sz) in [
                    (-1., Action::Cancel, "close", "×", if typeless { 11. } else { 13.5 }),
                    (1., Action::Confirm, "check", "✓", if typeless { 12. } else { 15. }),
                ] {
                    let btn_size = if typeless { 46. * 0.447 } else { 24. };
                    let x = CENTER + side * (width * 0.5 - 4. - btn_size * 0.5);
                    let hit = Rect::centered(x, pill_cy, btn_size, btn_size);
                    let hover = pointer.is_some_and(|(px, py)| hit.contains(px, py)) as usize;
                    let (color, ink) = if side > 0. {
                        (palette.confirm[hover], palette.confirm_ink)
                    } else {
                        (palette.cancel[hover], palette.cancel_ink)
                    };
                    scene.fill(hit, btn_size * 0.5, color);
                    scene.icon_glyph(hit, icon_name, icon_sz, fallback, if side > 0. { 16. } else { 14. }, ink);
                    scene.hits.push((hit, action));
                }
            }
        } else {
            // Processing water-wave fill + sinusoidal crest + 4 rising translucent bubbles.
            if processing(phase) || (phase == Phase::Completed && elapsed < 0.4) {
                let progress = if phase == Phase::Completed {
                    1.
                } else {
                    0.93 * (1. - (1. - elapsed / 4.2).max(0.).powi(3))
                };
                let wave_alpha = if phase == Phase::Completed {
                    ((0.4 - elapsed) / 0.22).clamp(0., 1.)
                } else {
                    1.0
                };
                let wave = opacity(palette.wave, wave_alpha);
                let wave_edge = opacity(palette.wave_edge, wave_alpha);
                for line in 0..height as usize {
                    let y = line as f32 + 0.5;
                    let radius = height * 0.5;
                    let inset = radius - (radius * radius - (y - radius).powi(2)).sqrt();
                    let crest = progress * width + 3.0 * (time * 3.8 + y * 0.22).sin();
                    let end = crest.min(width - inset);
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
                        if end < width - inset - 1.5 {
                            scene.fill(
                                Rect {
                                    x: pill.x + end - 1.2,
                                    y: pill.y + y - 0.5,
                                    w: 1.4,
                                    h: 1.,
                                },
                                0.5,
                                wave_edge,
                            );
                        }
                    }
                }
                // 4 drifting bubbles matching `WAVE_BUBBLES` in `OpenLessCapsule.tsx:27-32`.
                for (lx, ly, sz, delay, dur) in [
                    (0.18f32, 0.58f32, 3.5f32, 0.0f32, 2.8f32),
                    (0.42, 0.34, 2.5, 0.6, 3.1),
                    (0.64, 0.62, 3.0, 1.1, 2.6),
                    (0.82, 0.44, 2.5, 0.3, 2.9),
                ] {
                    let cycle = ((time + delay) % dur) / dur;
                    let bx = pill.x + 6. + (progress * width - 12.).max(0.) * lx + 5. * cycle;
                    let by = pill.y + height * ly + (4. - 9. * cycle);
                    let b_alpha = if cycle < 0.25 {
                        cycle / 0.25 * 0.85
                    } else if cycle < 0.80 {
                        0.85 - (cycle - 0.25) / 0.55 * 0.2
                    } else {
                        (1. - cycle) / 0.20 * 0.65
                    } * wave_alpha;
                    if bx > pill.x + 8. && bx < pill.x + progress * width - 4. && b_alpha > 0.02 {
                        scene.fill(
                            Rect::centered(bx, by, sz, sz),
                            sz * 0.5,
                            opacity(palette.wave_bubble, b_alpha),
                        );
                    }
                }
            }
            if !terminal(phase) && self.pending != Some(Action::Cancel) {
                scene.hits.push((pill, Action::Cancel));
            }
            if processing(phase) && elapsed < 4.2 && self.pending != Some(Action::Cancel) {
                // Per-character lens magnification wave synced with `ol-char-wave-lens`.
                let mut left = CENTER - text_width(&label, 12.) * 0.5;
                let last = label.chars().count().saturating_sub(1).max(1) as f32;
                for (i, ch) in label.chars().enumerate() {
                    let cell = char_width(ch, 12.);
                    let delay = 0.04 + (i as f32 / last).powf(1.55) * 0.96;
                    let phase_c = (elapsed - delay).rem_euclid(1.8);
                    let pulse = if phase_c < 0.22 {
                        phase_c / 0.22
                    } else if phase_c < 0.68 {
                        1.0 - (phase_c - 0.22) / 0.46
                    } else {
                        0.0
                    };
                    let color = lerp_color(
                        opacity(foreground, 0.82),
                        palette.shimmer_peak,
                        pulse,
                    );
                    let rect = Rect::centered(left + cell * 0.5, pill_cy - pulse * 0.6, cell + 5., height);
                    scene.label(rect, ch.to_string(), 12. + pulse * 2.2, color);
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

        // 2. LiveTranscriptPill (`LiveTranscriptPill.tsx` + `CapsuleStyles.css:627-741`):
        // Frosted full pill (`border-radius: 999px`) with spring width, clipped per-glyph birth,
        // and clean vertical clearance above background processing satellites.
        let clean_transcript = self.transcript.trim().replace(['\r', '\n'], " ");
        let show_live_transcript =
            self.page.is_none() && self.show_transcript && !terminal(phase) && !clean_transcript.is_empty();
        let pill_top = pill_cy - height * 0.5;
        let has_satellite = self.background_job.is_some() && (recording || processing(phase));
        let rail_floor = if has_satellite {
            // Satellite top edge is `pill_top - 20.0`; clear it cleanly before starting transcript rail.
            (pill_top - 20.0).min(pill_top - if siri { SIRI_RAIL_GAP } else { CLASSIC_RAIL_GAP })
                - 6.0
        } else {
            pill_top - if siri { SIRI_RAIL_GAP } else { CLASSIC_RAIL_GAP }
        };
        let transcript_h = if self.style == CapsuleStyle::Classic {
            44.0
        } else {
            TRANSCRIPT_HEIGHT
        };
        let transcript_cy = rail_floor - transcript_h * 0.5;

        if show_live_transcript {
            self.sync_transcript_glyphs(&clean_transcript, now);
            let font_sz = self.font;
            let inner_max = TRANSCRIPT_MAX_WIDTH - TRANSCRIPT_PAD_X * 2.0;

            // Select trailing glyphs that fit within `inner_max` (right-anchored).
            let mut acc_w = 0.0f32;
            let mut start_idx = self.glyphs.len();
            for (idx, g) in self.glyphs.iter().enumerate().rev() {
                let w = char_width(g.ch, font_sz) + 0.8;
                if acc_w + w > inner_max && start_idx < self.glyphs.len() {
                    break;
                }
                acc_w += w;
                start_idx = idx;
            }
            let overflowing = start_idx > 0;
            let visible_glyphs = &self.glyphs[start_idx..];
            let target_w = (acc_w + TRANSCRIPT_PAD_X * 2.0)
                .clamp(TRANSCRIPT_MIN_WIDTH, TRANSCRIPT_MAX_WIDTH);

            // Critically-damped spring for smooth pill width expansion (`INSERT_TEXT_MOTION.widthSpring`).
            let k = 330.0f32;
            let c_damp = 40.0f32;
            let mass = 0.9f32;
            let force = k * (target_w - self.transcript_width) - c_damp * self.transcript_width_vel;
            self.transcript_width_vel += (force / mass) * delta;
            self.transcript_width = (self.transcript_width + self.transcript_width_vel * delta)
                .clamp(TRANSCRIPT_MIN_WIDTH, TRANSCRIPT_MAX_WIDTH);
            if (target_w - self.transcript_width).abs() < 0.3 && self.transcript_width_vel.abs() < 0.5 {
                self.transcript_width = target_w;
                self.transcript_width_vel = 0.0;
            }

            let pill_rect = Rect::centered(CENTER, transcript_cy, self.transcript_width, transcript_h);
            scene.panel(
                pill_rect,
                transcript_h * 0.5,
                frost_palette.transcript_fill,
                Some((0.5, frost_palette.transcript_border)),
            );

            // Render right-anchored glyphs clipped strictly inside `pill_inner` so rising birth
            // and width-spring transitions never bleed outside the rounded pill border.
            let pill_clip = Rect {
                x: pill_rect.x + TRANSCRIPT_PAD_X * 0.5,
                y: pill_rect.y + 2.0,
                w: (pill_rect.w - TRANSCRIPT_PAD_X).max(0.0),
                h: (pill_rect.h - 4.0).max(0.0),
            };
            let right_anchor = pill_rect.x + pill_rect.w - TRANSCRIPT_PAD_X;
            let left_clip = pill_rect.x + TRANSCRIPT_PAD_X;
            let mut cursor_x = right_anchor - acc_w;
            for g in visible_glyphs {
                let gw = char_width(g.ch, font_sz) + 0.8;
                let gx_center = cursor_x + gw * 0.5;
                let born_elapsed = if now >= g.born_at {
                    now.saturating_duration_since(g.born_at).as_secs_f32()
                } else {
                    0.0
                };
                let t = (born_elapsed / TRANSCRIPT_BORN_FADE_S).clamp(0.0, 1.0);
                let ease = 1.0 - (1.0 - t).powi(3);
                let y_off = TRANSCRIPT_BORN_Y * (1.0 - ease);
                // Left-edge fade matching `mask-image: linear-gradient(to right, transparent, #000 22px)`.
                let edge_fade = if overflowing {
                    ((cursor_x - left_clip) / 22.0).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let alpha = ease * edge_fade;
                if alpha > 0.02 && cursor_x + gw >= pill_clip.x && cursor_x <= pill_clip.x + pill_clip.w {
                    scene.label_clipped(
                        Rect::centered(gx_center, transcript_cy + y_off, gw + 4.0, transcript_h),
                        pill_clip,
                        g.ch.to_string(),
                        font_sz,
                        opacity(frost_palette.transcript_ink, alpha),
                    );
                }
                cursor_x += gw;
            }
        } else if clean_transcript.is_empty() && !self.glyphs.is_empty() {
            self.glyphs.clear();
            self.last_transcript.clear();
            self.transcript_width = TRANSCRIPT_MIN_WIDTH;
            self.transcript_width_vel = 0.0;
        }

        // 3. Status Lane (`CapsuleTranslationBadge` / `CapsuleStyleBadge` / `CapsuleReferenceBadge`)
        // Positioned above transcript rail when visible (`capsuleLayout.ts:71-76`), else above pill.
        let badge_cy = if show_live_transcript {
            transcript_cy - transcript_h * 0.5 - 8.0 - 14.0
        } else {
            rail_floor - 14.0
        };
        let has_badge = recording && !self.badge.is_empty();
        let has_ref = recording && self.reference_count > 0;
        if has_badge || has_ref {
            let ref_text = if has_ref {
                Some(format!("📎 {}", self.reference_count))
            } else {
                None
            };
            let badge_w = if has_badge {
                (text_width(&self.badge, 11.) + 32.).clamp(78., 280.)
            } else {
                0.
            };
            let ref_w = ref_text
                .as_deref()
                .map(|t| (text_width(t, 11.) + 20.).clamp(48., 110.))
                .unwrap_or(0.);
            let total_w = badge_w + ref_w + if has_badge && has_ref { 6. } else { 0. };
            let mut x_cursor = CENTER - total_w * 0.5;
            if has_badge {
                let badge_rect = Rect {
                    x: x_cursor,
                    y: badge_cy - 14.,
                    w: badge_w,
                    h: 28.,
                };
                scene.panel(
                    badge_rect,
                    8.,
                    palette.fill,
                    palette.border.map(|(_, ink)| (0.5, ink)),
                );
                let selectable = !self.choices.is_empty();
                scene.label(
                    badge_rect,
                    format!("{}{}", self.badge, if selectable { " ⌄" } else { "" }),
                    11.,
                    palette.ink,
                );
                if selectable {
                    scene.hits.push((badge_rect, Action::Picker));
                }
                x_cursor += badge_w + 6.;
            }
            if let Some(ref_label) = ref_text {
                let ref_rect = Rect {
                    x: x_cursor,
                    y: badge_cy - 14.,
                    w: ref_w,
                    h: 28.,
                };
                scene.panel(
                    ref_rect,
                    8.,
                    palette.fill,
                    palette.border.map(|(_, ink)| (0.5, ink)),
                );
                scene.label(ref_rect, ref_label, 11., palette.ink);
            }
        }

        // 4. Picker menu (style / target language)
        if let Some(page) = self.page.filter(|_| recording) {
            let start = page * 4;
            let entries = self.choices.iter().skip(start).take(4);
            let mut y = badge_cy - 31.;
            for (name, action) in entries {
                let row = Rect::centered(CENTER, y, 204., 26.);
                let hover = pointer.is_some_and(|(px, py)| row.contains(px, py)) as usize;
                scene.fill(row, 6., palette.row[hover]);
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
                    let rect = Rect::centered(CENTER + x, badge_cy - 31., 26., 26.);
                    let hover = pointer.is_some_and(|(px, py)| rect.contains(px, py)) as usize;
                    scene.fill(rect, 13., palette.row[hover]);
                    scene.label(rect, icon.into(), 18., palette.ink);
                    scene.hits.push((rect, Action::Page(destination)));
                }
            }
        }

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

fn char_width(ch: char, size: f32) -> f32 {
    match ch {
        ' ' => size * 0.30,
        'i' | 'l' | 'I' | '!' | '|' | '\'' | '.' | ',' | ':' | ';' => size * 0.32,
        'f' | 'j' | 'r' | 't' | '(' | ')' | '[' | ']' | '-' => size * 0.42,
        'm' | 'w' | 'M' | 'W' => size * 0.84,
        c if c.is_ascii_uppercase() => size * 0.66,
        c if c.is_ascii_punctuation() || c == '·' => size * 0.44,
        c if c.is_ascii() => size * 0.56,
        _ => size,
    }
}

fn text_width(text: &str, size: f32) -> f32 {
    text.chars().map(|ch| char_width(ch, size)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipts_sleep_until_fade_and_then_expire() {
        let mut model = Model::new(SessionId::new(), Catalog::new("en"));
        for (phase, settled, fade) in [
            (Phase::Completed, 450, 990),
            (Phase::Cancelled, 260, 990),
            (Phase::Failed, 260, 2840),
        ] {
            model.state.phase = phase;
            let delay = |ms| model.frame_delay_at(model.phase_start + Duration::from_millis(ms));
            assert_eq!(delay(settled - 1), Some(Duration::ZERO));
            assert_eq!(delay(settled), Some(Duration::from_millis(fade - settled)));
            assert_eq!(delay(fade - 1), Some(Duration::from_millis(1)));
            assert_eq!(delay(fade), Some(Duration::ZERO));
            assert_eq!(delay(fade + 159), Some(Duration::ZERO));
            assert_eq!(delay(fade + 160), None);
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
        let classic_base = HEIGHT as f32 - 32.0;
        for (dark, fill, edge, ink, hover) in [
            (false, 0xffffffeb, 0x4f5b733d, 0x1d4ed8ff, 0x66748b2e),
            (true, 0x202734eb, 0xdae7ff42, 0xa7c7ffff, 0xe1ebff2e),
        ] {
            model.dark = dark;
            let scene = model.draw(Some((CENTER - 42., classic_base)));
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
            assert_eq!(scene.hit(CENTER - 42., classic_base), Some(Action::Cancel));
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
