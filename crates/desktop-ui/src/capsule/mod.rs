mod answer;
mod auxiliary;
pub(crate) mod cards;
mod control;
mod draw;
pub(crate) mod panel;
mod rail;
mod regions;
mod selection;
mod siri;
mod transition;
pub(crate) use crate::window_manager::{reduced_motion, transitions_disabled};

use crate::{
    Desktop,
    locale::Language,
    shell::Workspace,
    window_manager::{
        self, BASE_STAGE_WIDTH, CapsuleMetrics, ManagedOverlay, OverlayAnchor, logical_size_ceil,
    },
};
use gpui::{prelude::*, *};
use openless_capsule::{CapsulePopupState, Frame, ThemeMode, TranscriptStyle, style_menu};
use openless_core::{
    BackendEvent, BackendEventKind as Event, CapsuleDisplayMode, CapsulePayload,
    CapsuleState as Phase, CapsuleStyle, CapsuleTranscriptStyle, DictationPhase as D,
    DictationStateSnapshot as State, SessionId, UserPreferences, events::RecordingControlAction,
    types::TranscriptAccumulator,
};
use panel::Panel;
use std::{cell::Cell, rc::Rc, sync::Arc, time::Duration};
use unicode_segmentation::UnicodeSegmentation;

const STAGE_WIDTH: f32 = BASE_STAGE_WIDTH;
#[cfg(target_os = "macos")]
const CAPSULE_REUSE_TTL: Duration = Duration::from_secs(20);

fn should_skip_starting_queries(phase: Phase, warming: bool) -> bool {
    phase == Phase::Recording && warming
}

fn preserve_live_sequence(
    existing: Option<&Frame>,
    next_session: Option<&str>,
    incoming: u64,
    allow_floor_one: bool,
) -> u64 {
    if let Some(frame) = existing
        && frame.sequence > 0
        && next_session.is_some_and(|id| !id.is_empty() && frame.session_id == id)
        && (incoming == 0 || incoming < frame.sequence)
    {
        return frame.sequence;
    }
    if allow_floor_one && incoming == 0 {
        1
    } else {
        incoming
    }
}

#[cfg(any(target_os = "macos", test))]
fn should_park_overlay(
    is_macos: bool,
    show_capsule: bool,
    preview: bool,
    selection_polish: bool,
    window_count: usize,
) -> bool {
    is_macos && show_capsule && !preview && !selection_polish && window_count == 1
}

#[cfg(target_os = "macos")]
struct ParkedOverlay {
    overlay: ManagedOverlay<Panel>,
    scale_factor: f32,
    parked_at: std::time::Instant,
}

pub(crate) fn display_mode(prefs: &UserPreferences) -> CapsuleDisplayMode {
    prefs
        .capsule_display_mode_v2
        .unwrap_or(prefs.capsule_display_mode)
}

pub(crate) fn normalize_style(style: CapsuleStyle) -> CapsuleStyle {
    match style {
        CapsuleStyle::Siri => CapsuleStyle::Siri,
        CapsuleStyle::Classic | CapsuleStyle::Typeless => CapsuleStyle::Classic,
    }
}

pub(crate) fn capsule_style(prefs: &UserPreferences) -> CapsuleStyle {
    normalize_style(prefs.capsule_style)
}

fn transcript_size(prefs: &UserPreferences) -> f32 {
    prefs.capsule_transcript_font_size.clamp(12, 20) as f32
}

fn transcript_style(prefs: &UserPreferences) -> TranscriptStyle {
    match prefs.capsule_transcript_style {
        CapsuleTranscriptStyle::Default => TranscriptStyle::Default,
        CapsuleTranscriptStyle::Aurora => TranscriptStyle::Aurora,
    }
}

fn uses_aurora_stage(frame: &Frame) -> bool {
    frame.transcript_style == TranscriptStyle::Aurora && frame.show_transcript
}

fn theme(prefs: &UserPreferences) -> ThemeMode {
    use openless_core::shared_types::ThemeMode as Mode;
    match prefs.theme_mode {
        Mode::Dark => ThemeMode::Dark,
        Mode::Light => ThemeMode::Light,
        Mode::System => ThemeMode::System,
    }
}

#[derive(Default)]
pub struct Overlay {
    answers: answer::Answers,
    cards: cards::Cards,
    selection: Option<selection::Preview>,
    selection_request: u64,
    pub(crate) selection_inflight: u32,
    selection_pending: Option<SessionId>,
    windows: Vec<ManagedOverlay<Panel>>,
    owner: Option<SessionId>,
    pub(crate) audio: Option<SessionId>,
    frame: Option<Rc<Frame>>,
    screens: Vec<(DisplayId, Bounds<Pixels>)>,
    display_mode: Option<CapsuleDisplayMode>,
    aurora_stage: Option<bool>,
    scale_bits: u32,
    style: CapsuleStyle,
    language: &'static str,
    meter: Rc<Cell<f32>>,
    transcript: TranscriptAccumulator,
    transcript_through: u64,
    polish: PolishedCaption,
    caption_hidden: Option<SessionId>,
    caption_seeded: Option<SessionId>,
    jobs: Vec<State>,
    epoch: u64,
    preview: bool,
    #[cfg(target_os = "macos")]
    parked: Option<ParkedOverlay>,
    #[cfg(target_os = "macos")]
    park_evict_task: Option<Task<()>>,
    #[cfg(target_os = "macos")]
    park_epoch: u64,
}

impl Overlay {
    pub(crate) fn dismiss_picker(&self, id: SessionId, cx: &mut App) -> bool {
        let mut consumed = false;
        for window in &self.windows {
            consumed |= window
                .handle
                .update(cx, |panel, _, cx| panel.dismiss_picker(id, cx))
                .unwrap_or(false);
        }
        consumed
    }

    pub(crate) fn style_menu_event(&self, event: style_menu::Event, cx: &mut App) {
        if let Some(window) = self.windows.first() {
            let _ = window.handle.update(cx, |panel, _, cx| match event {
                style_menu::Event::Request(request) => panel.accept_request(&request, cx),
                event => panel.menu_event(event, cx),
            });
        }
    }

    fn pending_picker(&self, cx: &mut App) {
        if style_menu::requested()
            && let Some(request) = style_menu::pending("capsule")
        {
            self.style_menu_event(style_menu::Event::Request(request), cx);
        }
    }

    pub(crate) fn selection_active(&self) -> bool {
        self.selection.is_some()
    }
    pub(crate) fn is_visible(&self) -> bool {
        !self.windows.is_empty()
    }
    fn reset_session_state(&mut self) {
        self.owner = None;
        self.caption_hidden = None;
        self.caption_seeded = None;
        self.frame = None;
        self.screens.clear();
        self.display_mode = None;
        self.aurora_stage = None;
        self.scale_bits = 0;
        self.style = CapsuleStyle::Classic;
        self.meter.set(0.);
        self.preview = false;
        self.transcript = TranscriptAccumulator::default();
        self.transcript_through = 0;
        self.polish = PolishedCaption::default();
    }
    #[cfg(target_os = "macos")]
    fn take_parked(&mut self) -> Option<ParkedOverlay> {
        self.park_epoch = self.park_epoch.wrapping_add(1);
        self.park_evict_task = None;
        self.parked.take()
    }
    fn discard_parked(&mut self, cx: &mut App) {
        #[cfg(target_os = "macos")]
        if let Some(parked) = self.take_parked() {
            parked.overlay.close(cx);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = cx;
    }
    fn park_or_close(&mut self, show_capsule: bool, cx: &mut App) -> bool {
        #[cfg(target_os = "macos")]
        {
            let selection_polish = self
                .frame
                .as_ref()
                .is_some_and(|frame| frame.state.selection_polish);
            if should_park_overlay(
                true,
                show_capsule,
                self.preview,
                selection_polish,
                self.windows.len(),
            ) {
                style_menu::refresh();
                self.discard_parked(cx);
                if let Some(overlay) = self.windows.pop() {
                    let scale_factor = overlay
                        .handle
                        .update(cx, |panel, window, _| {
                            panel.park(window);
                            window_manager::park_overlay(window);
                            window.scale_factor()
                        })
                        .ok();
                    self.reset_session_state();
                    if let Some(scale_factor) = scale_factor.filter(|s| s.is_finite() && *s > 0.0) {
                        self.parked = Some(ParkedOverlay {
                            overlay,
                            scale_factor,
                            parked_at: std::time::Instant::now(),
                        });
                        return true;
                    }
                    overlay.close(cx);
                    return false;
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = show_capsule;
        self.close(cx);
        false
    }
    fn close(&mut self, cx: &mut App) {
        style_menu::refresh();
        self.discard_parked(cx);
        for overlay in self.windows.drain(..) {
            overlay.close(cx);
        }
        self.reset_session_state();
    }
    #[allow(clippy::too_many_arguments)]
    fn show(
        &mut self,
        frame: Frame,
        style: CapsuleStyle,
        scale: f32,
        desktop: &Arc<Desktop>,
        prefs: &UserPreferences,
        lang: Language,
        cx: &mut App,
    ) {
        let style = normalize_style(style);
        let metrics = CapsuleMetrics::for_scale(scale);
        let scale_bits = metrics.scale.to_bits();
        let mode = display_mode(prefs);
        let switched = self
            .frame
            .as_ref()
            .is_none_or(|old| old.session_id != frame.session_id);
        let aurora = uses_aurora_stage(&frame);
        let scale_changed = self.scale_bits != scale_bits;
        let relocate = switched
            || scale_changed
            || self.display_mode != Some(mode)
            || self.aurora_stage != Some(aurora)
            || self.windows.len() != self.screens.len()
            || self.windows.is_empty();
        let screens = relocate.then(|| {
            window_manager::targets(mode, cx)
                .into_iter()
                .map(|display| (display.id(), window_manager::work_area(display.as_ref())))
                .collect::<Vec<_>>()
        });
        let redraw = self.windows.is_empty()
            || self.windows.len() != self.screens.len()
            || scale_changed
            || self.aurora_stage != Some(aurora)
            || screens.as_ref().is_some_and(|s| s != &self.screens);
        self.display_mode = Some(mode);
        self.aurora_stage = Some(aurora);
        self.scale_bits = scale_bits;
        self.style = style;
        self.language = lang.code;
        self.meter.set(frame.state.audio_level.unwrap_or_default());
        let frame = Rc::new(frame);
        if redraw {
            if let Some(screens) = screens {
                self.screens = screens
            }
            for overlay in self.windows.drain(..) {
                overlay.close(cx);
            }
            #[cfg(target_os = "macos")]
            let mut reusable = self.take_parked();
            let height = if aurora {
                metrics.aurora_stage_height
            } else {
                metrics.stage_height
            };
            for (display, screen) in self.screens.iter().copied() {
                let screen_w = f32::from(screen.size.width);
                let width = if aurora {
                    rail::aurora_stage_width(screen_w)
                        .max(metrics.stage_width)
                        .min(screen_w)
                } else {
                    metrics.stage_width.min(screen_w)
                };
                let stage_size = logical_size_ceil(width, height);
                #[cfg(target_os = "macos")]
                if self.screens.len() == 1
                    && let Some(candidate) = reusable.take()
                {
                    let placed = window_manager::place_popup_in_work_area(
                        screen,
                        stage_size,
                        OverlayAnchor::BottomCenter,
                    );
                    let reused = if candidate.parked_at.elapsed() < CAPSULE_REUSE_TTL
                        && let Some(target_scale) = window_manager::display_scale(display)
                        && window_manager::overlay_reusable(
                            u32::from(candidate.overlay.display),
                            candidate.overlay.logical_size,
                            candidate.scale_factor,
                            u32::from(display),
                            placed.size,
                            target_scale,
                        ) {
                        let meter = self.meter.clone();
                        let frame_for_panel = frame.clone();
                        let desktop_for_panel = desktop.clone();
                        candidate
                            .overlay
                            .handle
                            .update(cx, |panel, window, cx| {
                                if (window.scale_factor() - target_scale).abs() >= 1e-3 {
                                    return false;
                                }
                                if !window_manager::prepare_reused_overlay(
                                    window,
                                    display,
                                    screen,
                                    stage_size,
                                    OverlayAnchor::BottomCenter,
                                ) {
                                    return false;
                                }
                                panel.reset_for_reuse(
                                    desktop_for_panel,
                                    frame_for_panel,
                                    lang,
                                    meter,
                                );
                                panel.set_style(style);
                                panel.set_scale(metrics.scale);
                                window.refresh();
                                cx.notify();
                                true
                            })
                            .unwrap_or(false)
                    } else {
                        false
                    };
                    if reused {
                        self.windows.push(candidate.overlay);
                        continue;
                    }
                    candidate.overlay.close(cx);
                }
                match window_manager::open_capsule_overlay(
                    display,
                    screen,
                    stage_size,
                    OverlayAnchor::BottomCenter,
                    cx,
                    |_, cx| {
                        cx.new(|_| {
                            let mut panel = Panel::new(
                                desktop.clone(),
                                frame.clone(),
                                lang,
                                self.meter.clone(),
                            );
                            panel.set_style(style);
                            panel.set_scale(metrics.scale);
                            #[cfg(target_os = "macos")]
                            panel.arm_reveal();
                            panel
                        })
                    },
                ) {
                    Ok(overlay) => self.windows.push(overlay),
                    Err(err) => log::warn!("Capsule window: {err}"),
                }
            }
            #[cfg(target_os = "macos")]
            if let Some(unused) = reusable {
                unused.overlay.close(cx);
            }
        } else {
            self.windows.retain(|overlay| {
                if switched {
                    overlay.reposition(cx);
                }
                overlay
                    .handle
                    .update(cx, |panel, _, cx| {
                        panel.present(frame.clone(), lang);
                        panel.set_style(style);
                        panel.set_scale(metrics.scale);
                        cx.notify();
                    })
                    .is_ok()
            });
        }
        self.frame = Some(frame);
        self.pending_picker(cx);
    }
    fn refresh(&mut self, l: Language, cx: &mut App) {
        let style = self.style;
        let scale = f32::from_bits(self.scale_bits);
        if let Some(frame) = &self.frame {
            for overlay in &self.windows {
                let _ = overlay.handle.update(cx, |panel, _, cx| {
                    panel.present(frame.clone(), l);
                    panel.set_style(style);
                    if self.scale_bits != 0 {
                        panel.set_scale(scale);
                    }
                    cx.notify();
                });
            }
        }
    }
}

fn pending(job: &State) -> bool {
    job.session_id.is_some() && matches!(job.phase, D::Transcribing | D::Polishing | D::Inserting)
}

fn phase(state: D) -> Phase {
    match state {
        D::Idle => Phase::Idle,
        D::Starting | D::Recording => Phase::Recording,
        D::Transcribing => Phase::Transcribing,
        D::Polishing | D::Inserting => Phase::Polishing,
        D::Completed => Phase::Done,
        D::Failed => Phase::Error,
        D::Cancelled => Phase::Cancelled,
    }
}
fn payload(state: &State) -> CapsulePayload {
    payload_with_style(state, CapsuleStyle::Classic)
}

fn waiting_for_audio(state: &State) -> bool {
    matches!(state.phase, D::Starting | D::Recording) && !state.recording_ready
}

fn payload_with_style(state: &State, style: CapsuleStyle) -> CapsulePayload {
    let warming = waiting_for_audio(state);
    CapsulePayload {
        state: phase(state.phase),
        session_id: state.session_id.map(|id| id.to_string()),
        level: if warming { 0. } else { state.level },
        elapsed_ms: state.elapsed_ms,
        message: state.message.clone(),
        warming,
        operating: false,
        selection_polish: false,
        qa: false,
        capsule_style: normalize_style(style),
        inserted_chars: None,
        style_pack_id: state.style_pack_id.clone(),
        style_pack_name: state.style_pack_name.clone(),
        skip_auto_style: state.skip_auto_style,
        translation: state.translation_active,
        reference_count: 0,
        reference_notice: None,
    }
}

fn insertion_message(code: &str) -> Option<&'static str> {
    Some(match code {
        "insertFailed" => "desktop.insertRecovery",
        "insertAccessRequired" => "desktop.insertBlocked",
        "insertClipboardProtected" => "desktop.clipboardProtected",
        "insertTargetChanged" | "input_target_changed" => "desktop.inputMoved",
        "insertOutcomeUnknown" => "desktop.insertUnconfirmed",
        _ => return None,
    })
}

fn failure_message(lang: Language, code: Option<&str>) -> SharedString {
    let code = code.unwrap_or_default();
    let key = match code {
        "empty_transcript" => "capsule.emptyTranscript",
        "PermissionDenied" => "desktop.openPermissions",
        _ => insertion_message(code).unwrap_or("desktop.dictationFailedTitle"),
    };
    lang.t(key)
}

fn should_report_failure_in_inbox(code: Option<&str>) -> bool {
    code != Some("empty_transcript")
}

fn should_notify_background_polish_fallback(
    completed_session: SessionId,
    owner: Option<SessionId>,
    polish_failed: bool,
) -> bool {
    polish_failed && Some(completed_session) != owner
}

fn polish_fallback_notification_key(session_id: SessionId) -> String {
    format!("dictation-polish-{session_id}")
}

fn polish_fallback_summary(
    lang: Language,
    inserted: &openless_core::types::InsertStatus,
    provider_failure: Option<openless_core::ProviderFailure>,
) -> String {
    use openless_core::types::InsertStatus;
    let delivered = lang.t(match inserted {
        InsertStatus::Inserted => "capsule.insertedRawFallback",
        InsertStatus::PasteSent => "capsule.pasteSentRawFallback",
        InsertStatus::CopiedFallback => "capsule.copiedRawFallback",
        InsertStatus::NotRequested => "capsule.savedRawFallback",
    });
    match provider_failure {
        Some(failure) => format!(
            "{delivered} · {}",
            crate::error_map::format_channel_test_error(&lang, failure.as_str())
        ),
        None => delivered.to_string(),
    }
}

fn make_frame(payload: CapsulePayload, seq: u64, prefs: &UserPreferences) -> Frame {
    let phase = match payload.state {
        Phase::Idle => "idle",
        Phase::Recording => "recording",
        Phase::Transcribing => "transcribing",
        Phase::Polishing => "polishing",
        Phase::Done => "completed",
        Phase::Cancelled => "cancelled",
        Phase::Error => "error",
    };
    let state = CapsulePopupState {
        phase: phase.into(),
        text: payload.message.unwrap_or_default(),
        translation_active: !payload.selection_polish && payload.translation,
        translation_target: (!payload.selection_polish)
            .then(|| prefs.translation_target_language.clone()),
        audio_level: (!payload.selection_polish).then_some(payload.level),
        warming: !payload.selection_polish && payload.warming,
        operating: !payload.selection_polish && payload.operating,
        inserted_chars: payload.inserted_chars,
        selection_polish: payload.selection_polish,
        qa: payload.qa,
        style_pack_id: (!payload.selection_polish)
            .then_some(payload.style_pack_id)
            .flatten(),
        style_pack_name: (!payload.selection_polish)
            .then_some(payload.style_pack_name)
            .flatten(),
        skip_auto_style: !payload.selection_polish && payload.skip_auto_style,
        reference_count: if payload.selection_polish {
            0
        } else {
            payload.reference_count
        },
        reference_notice: (!payload.selection_polish)
            .then_some(payload.reference_notice)
            .flatten(),
    };
    Frame {
        session_id: payload.session_id.unwrap_or_default(),
        sequence: seq,
        state,
        transcript: String::new(),
        show_transcript: !payload.selection_polish && prefs.capsule_transcript_enabled,
        transcript_hidden: false,
        transcript_font_size: transcript_size(prefs),
        transcript_style: transcript_style(prefs),
        processing_count: 0,
        processing_translation: false,
        processing_session_id: None,
        theme: theme(prefs),
        leaving: false,
        interactive: !payload.selection_polish
            && matches!(phase, "recording" | "polishing" | "transcribing"),
    }
}

impl Workspace {
    fn dismiss_after(&mut self, ms: u64, cx: &mut Context<Self>) {
        self.overlay.epoch += 1;
        let epoch = self.overlay.epoch;
        cx.spawn(async move |view, cx| {
            if ms > 0 {
                Timer::after(Duration::from_millis(ms)).await;
            }
            let _ = view.update(cx, |s, cx| {
                if epoch != s.overlay.epoch {
                    return;
                }
                if let Some(frame) = s.overlay.frame.as_mut().map(Rc::make_mut) {
                    frame.interactive = false;
                    frame.leaving = true;
                    frame.show_transcript = false;
                }
                s.overlay.refresh(s.lang, cx);
            });
            Timer::after(Duration::from_millis(
                crate::motion::TOOLBAR_EXIT_MS as u64 + 16,
            ))
            .await;
            let _ = view.update(cx, |s, cx| {
                if s.overlay.epoch == epoch && s.overlay.park_or_close(s.prefs.show_capsule, cx) {
                    s.schedule_park_eviction(cx);
                }
            });
        })
        .detach();
    }
    #[cfg(target_os = "macos")]
    fn schedule_park_eviction(&mut self, cx: &mut Context<Self>) {
        self.overlay.park_epoch = self.overlay.park_epoch.wrapping_add(1);
        let park_epoch = self.overlay.park_epoch;
        self.overlay.park_evict_task = Some(cx.spawn(async move |view, cx| {
            Timer::after(CAPSULE_REUSE_TTL).await;
            let _ = view.update(cx, |s, cx| {
                if s.overlay.park_epoch == park_epoch {
                    s.overlay.discard_parked(cx);
                }
            });
        }));
    }
    #[cfg(not(target_os = "macos"))]
    fn schedule_park_eviction(&mut self, _cx: &mut Context<Self>) {}
    fn meter_only(&mut self, state: &State, cx: &mut Context<Self>) -> bool {
        let Some(id) = state.session_id else {
            return false;
        };
        let overlay = &mut self.overlay;
        if !self.prefs.show_capsule
            || overlay.owner != Some(id)
            || overlay.windows.is_empty()
            || overlay.language != self.lang.code
            || overlay.preview
        {
            return false;
        }
        let Some(frame) = overlay.frame.as_ref() else {
            return false;
        };
        let current = &frame.state;
        let current_scale_bits =
            CapsuleMetrics::for_scale(window_manager::effective_capsule_scale(&self.scale))
                .scale
                .to_bits();
        if frame.leaving
            || current.phase != "recording"
            || current.selection_polish
            || current.qa
            || current.warming != waiting_for_audio(state)
            || current.translation_active != state.translation_active
            || current.skip_auto_style != state.skip_auto_style
            || current.style_pack_id != state.style_pack_id
            || current.style_pack_name != state.style_pack_name
            || current.text != state.message.as_deref().unwrap_or("")
            || frame.show_transcript != self.prefs.capsule_transcript_enabled
            || frame.transcript_font_size != transcript_size(&self.prefs)
            || frame.transcript_style != transcript_style(&self.prefs)
            || overlay.display_mode != Some(display_mode(&self.prefs))
            || overlay.style != capsule_style(&self.prefs)
            || overlay.scale_bits != current_scale_bits
        {
            return false;
        }
        if current.warming {
            return true;
        }
        if current.translation_active
            && self
                .desktop
                .core
                .dictation_translation_target()
                .filter(|s| s.session_id == id)
                .is_some_and(|target| {
                    current.translation_target.as_deref() != Some(&target.target_language)
                })
        {
            return false;
        }
        let (count, notice) = self.desktop.platform.reference_feedback(id);
        if current.reference_count != count || current.reference_notice != notice {
            return false;
        }
        self.set_meter(state.level, cx);
        true
    }

    fn set_meter(&mut self, level: f32, cx: &mut Context<Self>) {
        let overlay = &mut self.overlay;
        let level = if level.is_finite() {
            level.clamp(0., 1.)
        } else {
            0.
        };
        let previous = overlay.meter.replace(level);
        if previous != level {
            overlay.windows.retain(|overlay| {
                overlay
                    .handle
                    .update(cx, |panel, _, cx| panel.request_level(cx))
                    .is_ok()
            });
        }
    }

    fn history_notification_action(&self, id: Option<String>) -> crate::notifications::NotifAction {
        use crate::notifications::NotifAction;
        let has_id = id.is_some();
        let action = NotifAction::primary(
            self.t("desktop.viewHistory"),
            Rc::new(move |s, _, cx| {
                if let Some(id) = id.as_deref() {
                    s.reset_input(crate::actions::search_key_for_page(
                        crate::shell::Page::History,
                    ));
                    s.open_record_by_id(id, cx);
                    s.ui.refocus = true;
                } else {
                    s.go(crate::shell::Page::History, cx);
                }
            }),
        );
        if has_id {
            action.in_history(self.t("desktop.viewRecord"))
        } else {
            action.hide_in_history()
        }
    }

    fn report_dictation_failure(&mut self, state: &State, cx: &mut Context<Self>) {
        use crate::notifications::{NotifAction, NotifKind, NotificationSpec};
        if !should_report_failure_in_inbox(state.message.as_deref()) {
            return;
        }
        let code = state.message.as_deref().unwrap_or_default();
        let id = state.session_id.map(|s| s.to_string());
        let mut spec = NotificationSpec::new(
            self.t("desktop.dictationFailedTitle"),
            failure_message(self.lang, Some(code)),
            NotifKind::Error,
        );
        if let Some(id) = id.as_ref() {
            spec = spec.key(format!("dictation-{id}"));
        }
        spec = spec.action(self.history_notification_action(id.clone()));
        if code == "insertAccessRequired" && cfg!(target_os = "macos") {
            spec = spec.action(NotifAction::secondary(
                self.t("desktop.openPermissions"),
                Rc::new(|s, _, cx| s.open_permission("accessibility", cx)),
            ));
        } else if let Some(id) = id
            && insertion_message(code).is_some()
        {
            spec = spec.action(NotifAction::secondary(
                self.t("common.copy"),
                Rc::new(move |s, _, cx| {
                    let id = id.clone();
                    let core = s.desktop.core.clone();
                    s.work(
                        cx,
                        async move {
                            Ok(
                                tokio::task::spawn_blocking(move || core.read_history_entry(&id))
                                    .await??,
                            )
                        },
                        |s, result, cx| {
                            let text = result.ok().flatten().map(|row| {
                                if row.final_text.trim().is_empty() {
                                    row.raw_transcript
                                } else {
                                    row.final_text
                                }
                            });
                            if let Some(text) = text.filter(|text| !text.is_empty()) {
                                s.copy(text, cx);
                            } else {
                                s.toast(s.t("insertFallbackCard.copyFailed"), true, cx);
                            }
                        },
                    );
                }),
            ));
        }
        self.notify(spec, cx);
    }

    fn present_capsule(&mut self, mut payload: CapsulePayload, seq: u64, cx: &mut Context<Self>) {
        if payload.state == Phase::Error
            && !payload.selection_polish
            && !payload.qa
            && payload.message.as_deref() != Some("empty_transcript")
        {
            payload.message =
                Some(failure_message(self.lang, payload.message.as_deref()).to_string());
        }
        if !self.prefs.show_capsule && !self.overlay.preview && !payload.selection_polish {
            self.overlay.close(cx);
            return;
        }
        let state = payload.state;
        let selection_notice = payload.selection_polish;
        let has_message = payload
            .message
            .as_deref()
            .is_some_and(|text| !text.trim().is_empty());
        let session = payload
            .session_id
            .as_deref()
            .and_then(|s| uuid::Uuid::parse_str(s).ok())
            .map(SessionId::from_uuid);
        let skip_starting_queries = should_skip_starting_queries(state, payload.warming);
        if !selection_notice {
            if session != self.overlay.owner {
                self.overlay.transcript = TranscriptAccumulator::default();
                self.overlay.transcript_through = 0;
                self.overlay.polish = PolishedCaption::default();
                self.overlay.caption_seeded = None;
                self.overlay.owner = session;
            }
            let needs_seed = !skip_starting_queries
                && (session != self.overlay.caption_seeded
                    || self
                        .overlay
                        .frame
                        .as_ref()
                        .is_none_or(|f| !f.show_transcript));
            if needs_seed
                && self.prefs.capsule_transcript_enabled
                && matches!(
                    state,
                    Phase::Recording | Phase::Transcribing | Phase::Polishing
                )
                && let Some(id) = session
            {
                self.seed_caption(id);
            }
            if !self.overlay.preview
                && !skip_starting_queries
                && let Some(id) = session
            {
                (payload.reference_count, payload.reference_notice) =
                    self.desktop.platform.reference_feedback(id);
            }
        }
        let style = capsule_style(&self.prefs);
        payload.capsule_style = style;
        let mut frame = make_frame(payload, seq, &self.prefs);
        if !selection_notice {
            if frame.state.translation_active && !skip_starting_queries {
                frame.state.translation_target = self
                    .desktop
                    .core
                    .dictation_translation_target()
                    .filter(|s| Some(s.session_id) == session)
                    .map(|s| s.target_language)
                    .or(frame.state.translation_target);
            }
            frame.transcript_hidden = session.is_some() && self.overlay.caption_hidden == session;
            if frame.show_transcript
                && !frame.transcript_hidden
                && !matches!(state, Phase::Done | Phase::Error | Phase::Cancelled)
            {
                frame.transcript = self.overlay.caption_tail(&frame);
            }
            project_jobs(&mut frame, &self.overlay.jobs);
        }
        let scale = window_manager::effective_capsule_scale(&self.scale);
        self.overlay.epoch += 1;
        self.overlay.show(
            frame,
            style,
            scale,
            &self.desktop,
            &self.prefs,
            self.lang,
            cx,
        );
        match state {
            Phase::Error => self.dismiss_after(3200, cx),
            Phase::Done => self.dismiss_after(2500, cx),
            Phase::Cancelled if selection_notice && has_message => self.dismiss_after(2500, cx),
            Phase::Cancelled => self.dismiss_after(0, cx),
            _ => {}
        }
    }

    fn seed_caption(&mut self, id: SessionId) -> bool {
        let Some((through, transcript)) = self.desktop.core.dictation_transcript_snapshot(id)
        else {
            return false;
        };
        self.overlay.transcript = transcript;
        self.overlay.transcript_through = through;
        self.overlay.caption_seeded = Some(id);
        true
    }

    pub(crate) fn sync_live_capsule(&mut self, sequence: u64, cx: &mut Context<Self>) {
        if !self.prefs.show_capsule {
            self.overlay.answers.close(cx);
            self.overlay.discard_parked(cx);
        }
        if !self.overlay.preview && self.overlay.audio.is_none() && self.overlay.jobs.is_empty() {
            return;
        }
        if !self.prefs.show_capsule {
            style_menu::invalidate();
            self.overlay.epoch += 1;
            self.overlay.close(cx);
            return;
        }
        if self.overlay.preview {
            if let Some(frame) = self.overlay.frame.as_deref().filter(|f| !f.leaving) {
                let mut frame = frame.clone();
                frame.show_transcript = self.prefs.capsule_transcript_enabled;
                frame.transcript_font_size = transcript_size(&self.prefs);
                frame.transcript_style = transcript_style(&self.prefs);
                frame.theme = theme(&self.prefs);
                let style = capsule_style(&self.prefs);
                let scale = window_manager::effective_capsule_scale(&self.scale);
                self.overlay.show(
                    frame,
                    style,
                    scale,
                    &self.desktop,
                    &self.prefs,
                    self.lang,
                    cx,
                );
            }
            return;
        }
        let snapshot = self.desktop.core.snapshot();
        let next_session = matches!(
            snapshot.dictation.phase,
            D::Starting | D::Recording | D::Transcribing | D::Polishing | D::Inserting
        )
        .then_some(snapshot.dictation.session_id)
        .flatten()
        .map(|id| id.to_string())
        .or_else(|| {
            snapshot
                .processing_dictations
                .iter()
                .find(|job| pending(job))
                .and_then(|job| job.session_id.map(|id| id.to_string()))
        });
        let effective_seq = preserve_live_sequence(
            self.overlay.frame.as_deref(),
            next_session.as_deref(),
            sequence,
            true,
        );
        self.recover_capsule(
            effective_seq,
            snapshot.dictation,
            snapshot.processing_dictations,
            cx,
        );
    }

    pub(crate) fn recover_capsule(
        &mut self,
        sequence: u64,
        capture: State,
        jobs: Vec<State>,
        cx: &mut Context<Self>,
    ) {
        let recording = matches!(capture.phase, D::Starting | D::Recording);
        let audio = capture.session_id.filter(|_| recording);
        if self.overlay.audio != audio {
            self.overlay.audio = audio;
            self.desktop.platform.set_recording_escape(audio.is_some());
        }
        self.overlay.jobs = jobs.into_iter().filter(pending).collect();
        if recording {
            self.overlay.preview = false;
            self.reset_feedback(cx);
        }
        if self.overlay.preview {
            return;
        }
        let active = if capture.session_id.is_some()
            && matches!(
                capture.phase,
                D::Starting | D::Recording | D::Transcribing | D::Polishing | D::Inserting
            ) {
            Some(&capture)
        } else {
            self.overlay.jobs.first()
        };
        if let Some(active) = active {
            let value = payload(active);
            let active_session_id = active.session_id;
            if let Some(id) = active_session_id
                && self.overlay.owner == Some(id)
                && self
                    .overlay
                    .frame
                    .as_ref()
                    .is_some_and(|f| f.show_transcript)
                && self.prefs.show_capsule
                && self.prefs.capsule_transcript_enabled
            {
                self.seed_caption(id);
            }
            let effective_seq = preserve_live_sequence(
                self.overlay.frame.as_deref(),
                value.session_id.as_deref(),
                sequence,
                false,
            );
            self.present_capsule(value, effective_seq, cx);
        } else {
            self.overlay.epoch += 1;
            self.overlay.close(cx);
            self.show_feedback(cx);
        }
    }

    pub(crate) fn check_recording_surface(&mut self, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = view.update(cx, |s, cx| {
                if !s.prefs.show_capsule || s.overlay.audio.is_some() {
                    return;
                }
                let snapshot = s.desktop.core.snapshot();
                let state = snapshot.dictation;
                if matches!(state.phase, D::Starting | D::Recording) && state.session_id.is_some() {
                    s.overlay.preview = false;
                    s.present_capsule(payload(&state), 1, cx);
                }
            });
        });
    }
    pub(crate) fn hide_idle_recording(&mut self, cx: &mut Context<Self>) {
        if self.overlay.preview
            || !self.overlay.jobs.is_empty()
            || self.overlay.frame.as_ref().is_none_or(|v| {
                v.leaving
                    || v.state.selection_polish
                    || v.state.qa
                    || !matches!(
                        v.state.phase.as_str(),
                        "recording" | "polishing" | "transcribing"
                    )
            })
        {
            return;
        }
        let epoch = self.overlay.epoch;
        cx.spawn(async move |view, cx| {
            Timer::after(Duration::from_millis(120)).await;
            let _ = view.update(cx, |s, cx| {
                if epoch != s.overlay.epoch {
                    return;
                }
                let state = s.desktop.core.snapshot();
                if state.dictation.session_id.is_none() && state.processing_dictations.is_empty() {
                    s.dismiss_after(0, cx);
                }
            });
        })
        .detach();
    }

    pub fn capsule_event(&mut self, event: &BackendEvent, cx: &mut Context<Self>) {
        match &event.kind {
            Event::QaState(state) => {
                self.answer_event(event.session_id, event.sequence, state, cx);
                return;
            }
            Event::BackendStopping | Event::InsertFallback(_) => self.overlay.answers.close(cx),
            Event::DictationStateChanged(state)
                if matches!(state.phase, D::Starting | D::Recording)
                    && self.overlay.audio != state.session_id =>
            {
                self.overlay.answers.close(cx);
            }
            _ => {}
        }
        let had_selection_preview = match &event.kind {
            Event::SelectionStateChanged(snapshot) => self
                .overlay
                .selection
                .as_ref()
                .is_some_and(|view| snapshot.session_id == Some(view.id)),
            _ => false,
        };
        if let Event::SelectionStateChanged(snapshot) = &event.kind
            && snapshot.phase != openless_core::SelectionPhase::Preview
        {
            self.selection_window(snapshot, cx);
        }
        match &event.kind {
            Event::SmartMicStatusChanged(_)
                if !self.overlay.preview
                    && self.overlay.owner.is_some()
                    && self.overlay.owner == event.session_id =>
            {
                self.overlay.refresh(self.lang, cx);
            }
            Event::DictationStateChanged(state) => {
                // A later recording owns the capsule but must not swallow an earlier failure.
                if state.phase == D::Failed {
                    self.report_dictation_failure(state, cx);
                }
                let capture = matches!(state.phase, D::Starting | D::Recording);
                if capture {
                    self.overlay.preview = false;
                    if state.session_id == self.overlay.audio {
                        if !self.prefs.show_capsule {
                            return;
                        }
                        if self.meter_only(state, cx) {
                            return;
                        }
                    }
                    if state.session_id != self.overlay.audio {
                        self.overlay.audio = state.session_id;
                        self.desktop.platform.set_recording_escape(true);
                    }
                } else {
                    if self.overlay.audio.is_some()
                        && (self.overlay.audio == state.session_id
                            || self.desktop.core.snapshot().dictation.session_id.is_none())
                    {
                        self.overlay.audio = None;
                        self.desktop.platform.set_recording_escape(false);
                    }
                    if self.overlay.audio.is_some() || self.overlay.preview {
                        return;
                    }
                    if state.session_id.is_some()
                        && self.overlay.owner.is_some()
                        && state.session_id != self.overlay.owner
                    {
                        return;
                    }
                }
                if matches!(state.phase, D::Cancelled | D::Failed | D::Completed)
                    && self
                        .overlay
                        .jobs
                        .iter()
                        .any(|job| job.session_id != state.session_id)
                {
                    let snapshot = self.desktop.core.snapshot();
                    self.overlay.jobs = snapshot
                        .processing_dictations
                        .into_iter()
                        .filter(|job| job.session_id != state.session_id && pending(job))
                        .collect();
                    if let Some(job) = self.overlay.jobs.first() {
                        let next = payload(job);
                        self.present_capsule(next, event.sequence, cx);
                        return;
                    }
                }
                if state.phase == D::Idle {
                    if let Some(job) = self.overlay.jobs.first() {
                        self.present_capsule(payload(job), event.sequence, cx);
                    } else if self.overlay.frame.as_ref().is_some_and(|f| {
                        !f.state.selection_polish
                            && matches!(
                                f.state.phase.as_str(),
                                "recording" | "transcribing" | "polishing"
                            )
                    }) {
                        self.dismiss_after(140, cx);
                    }
                    return;
                }
                if state.phase == D::Completed
                    && self
                        .overlay
                        .frame
                        .as_ref()
                        .is_some_and(|f| f.state.phase == "completed")
                {
                    return;
                }
                if capture {
                    let mut frame = state.clone();
                    // Show Starting immediately without cloning the full backend snapshot;
                    // style gestures emit their own DictationStateChanged and Recording reconciles.
                    if state.phase != D::Starting {
                        style_menu::project_current_style(
                            &mut frame,
                            &self.desktop.core.snapshot().dictation,
                        );
                    }
                    self.present_capsule(payload(&frame), event.sequence, cx);
                } else {
                    self.present_capsule(payload(state), event.sequence, cx);
                }
            }
            Event::DictationJobsChanged(jobs) => {
                self.overlay.jobs = jobs.iter().filter(|v| pending(v)).cloned().collect();
                let active = self.desktop.core.snapshot().dictation;
                if !matches!(active.phase, D::Recording | D::Starting) && !self.overlay.preview {
                    if self.overlay.audio.take().is_some() {
                        self.desktop.platform.set_recording_escape(false);
                    }
                    if let Some(job) = self.overlay.jobs.first() {
                        self.present_capsule(payload(job), event.sequence, cx);
                    } else if active.session_id.is_none()
                        && self.overlay.frame.as_ref().is_some_and(|f| {
                            !f.leaving
                                && !f.state.selection_polish
                                && !f.state.qa
                                && panel::processing(&f.state.phase)
                        })
                    {
                        self.dismiss_after(0, cx);
                    }
                } else if let Some(frame) = self
                    .overlay
                    .frame
                    .as_mut()
                    .filter(|f| !f.state.selection_polish)
                {
                    project_jobs(Rc::make_mut(frame), &self.overlay.jobs);
                    self.overlay.refresh(self.lang, cx);
                }
            }
            Event::DictationCompleted(result) => {
                if should_notify_background_polish_fallback(
                    result.session_id,
                    self.overlay.owner,
                    result.polish_failed,
                ) {
                    let body = polish_fallback_summary(
                        self.lang,
                        &result.inserted,
                        result.provider_failure,
                    );
                    let spec = crate::notifications::NotificationSpec::new(
                        self.t("desktop.polishFallbackTitle"),
                        body,
                        crate::notifications::NotifKind::Warning,
                    )
                    .key(polish_fallback_notification_key(result.session_id))
                    .action(
                        self.history_notification_action(Some(result.session_id.to_string())),
                    );
                    self.notify(spec, cx);
                    return;
                }
                if Some(result.session_id) != self.overlay.owner {
                    return;
                }
                let mut status = payload(&State::default());
                status.state = Phase::Done;
                status.session_id = Some(result.session_id.to_string());
                use openless_core::types::InsertStatus;
                if result.polish_failed {
                    status.message = Some(polish_fallback_summary(
                        self.lang,
                        &result.inserted,
                        result.provider_failure,
                    ));
                } else {
                    match result.inserted {
                        InsertStatus::Inserted => {
                            status.inserted_chars =
                                Some(result.polished_text.chars().count() as u32)
                        }
                        InsertStatus::PasteSent => {
                            status.message = Some(self.t("history.pasteSent").to_string())
                        }
                        InsertStatus::CopiedFallback => {
                            status.message = Some(self.t("common.copied").to_string())
                        }
                        InsertStatus::NotRequested => {
                            status.message = Some(self.t("common.saved").to_string())
                        }
                    }
                }
                status.elapsed_ms = result.duration_ms;
                self.present_capsule(status, event.sequence, cx);
            }
            Event::PolishDelta(delta)
                if event.session_id.is_some()
                    && event.session_id == self.overlay.owner
                    && self.prefs.capsule_transcript_enabled
                    && self.overlay.frame.as_ref().is_some_and(|frame| {
                        frame.state.phase == "polishing"
                            && !frame.state.selection_polish
                            && !frame.state.qa
                            && !frame.leaving
                            && frame.show_transcript
                    }) =>
            {
                if self.overlay.polish.apply(event.sequence, delta) {
                    self.refresh_caption(event.sequence, cx);
                }
            }
            Event::TranscriptDelta(delta)
                if event.session_id.is_some()
                    && event.session_id == self.overlay.owner
                    && self.prefs.capsule_transcript_enabled
                    && event.sequence > self.overlay.transcript_through =>
            {
                if self.overlay.transcript.apply(delta).is_err() {
                    if !event.session_id.is_some_and(|id| self.seed_caption(id)) {
                        return;
                    }
                } else {
                    self.overlay.transcript_through = event.sequence;
                }
                self.refresh_caption(event.sequence, cx);
            }
            Event::VoiceActivationStateChanged(status) => {
                if let Some(enabled) = self
                    .desktop
                    .platform
                    .activation_feedback(&self.desktop.core, status)
                    && self.prefs.show_capsule
                    && !self.overlay.preview
                    && self.overlay.audio.is_none()
                    && self.overlay.selection.is_none()
                    && !self.overlay.cards.visible()
                    && self.overlay.jobs.is_empty()
                    && self.desktop.core.less_computer_active_session().is_none()
                    && matches!(
                        self.desktop.core.snapshot().dictation.phase,
                        D::Idle | D::Failed | D::Cancelled | D::Completed
                    )
                    && !self.overlay.frame.as_ref().is_some_and(|frame| {
                        frame.state.selection_polish
                            || matches!(
                                frame.state.phase.as_str(),
                                "recording" | "transcribing" | "polishing"
                            )
                    })
                {
                    let mut message = payload(&State::default());
                    message.state = Phase::Done;
                    message.message = Some(
                        self.t(if enabled {
                            "settings.recording.voiceActivationListening"
                        } else {
                            "settings.recording.voiceActivationPaused"
                        })
                        .to_string(),
                    );
                    self.present_capsule(message, event.sequence, cx)
                }
                if self.page == crate::shell::Page::Settings {
                    cx.notify()
                }
            }
            Event::PreferencesChanged(_) => {
                style_menu::refresh();
                self.overlay.language = "";
            }
            Event::RecordingControlRequested(request) => {
                let cancelled = request.action == RecordingControlAction::Cancel;
                self.control_recording(request.session_id, cancelled);
                if self.prefs.show_capsule && !self.overlay.preview {
                    let mut notice = payload(&State::default());
                    notice.state = Phase::Done;
                    notice.message = Some(
                        self.t(if cancelled {
                            "desktop.recordingAutoStoppedSilence"
                        } else {
                            "desktop.recordingAutoStoppedLimit"
                        })
                        .to_string(),
                    );
                    self.present_capsule(notice, event.sequence, cx);
                }
            }
            Event::SelectionStateChanged(selection)
                if self.overlay.audio.is_none() && !self.overlay.preview =>
            {
                use openless_core::SelectionPhase::*;
                let mut status = payload(&State::default());
                status.selection_polish = true;
                status.session_id = selection.session_id.map(|s| s.to_string());
                let (phase, text) = match selection.phase {
                    Capturing => {
                        self.overlay.selection_pending = selection.session_id;
                        if let Some(id) = selection.session_id {
                            let seq = event.sequence;
                            cx.spawn(async move |view, cx| {
                                Timer::after(Duration::from_millis(90)).await;
                                let _ = view.update(cx, |s, cx| {
                                    if s.overlay.selection_pending != Some(id)
                                        || s.overlay.audio.is_some()
                                        || s.overlay.preview
                                    {
                                        return;
                                    }
                                    s.overlay.selection_pending = None;
                                    let mut pending = payload(&State::default());
                                    pending.selection_polish = true;
                                    pending.session_id = Some(id.to_string());
                                    pending.state = Phase::Polishing;
                                    pending.message =
                                        Some(s.t("capsule.selectionPolish.polishing").to_string());
                                    s.present_capsule(pending, seq, cx);
                                });
                            })
                            .detach();
                        }
                        return;
                    }
                    Applying => {
                        self.overlay.selection_pending = None;
                        (
                            Phase::Polishing,
                            self.t("capsule.selectionPolish.polishing").to_string(),
                        )
                    }
                    Preview => {
                        self.overlay.selection_pending = None;
                        return;
                    }
                    Completed => {
                        self.overlay.selection_pending = None;
                        let text = match selection.insert_outcome {
                            Some(openless_core::InsertOutcome::CopiedFallback) => {
                                self.t("common.copied")
                            }
                            Some(openless_core::InsertOutcome::PasteSent) => {
                                self.t("history.pasteSent")
                            }
                            _ => selection
                                .source_text
                                .as_deref()
                                .and_then(|src| {
                                    crate::selection_voice::original_recovery_message(
                                        self.lang, src,
                                    )
                                })
                                .unwrap_or_else(|| self.t("capsule.selectionPolish.replaced")),
                        };
                        (Phase::Done, text.to_string())
                    }
                    Failed => {
                        self.overlay.selection_pending = None;
                        if self.overlay.selection_inflight > 0
                            || self.overlay.selection.is_some()
                            || had_selection_preview
                        {
                            return;
                        }
                        (
                            Phase::Error,
                            self.t("capsule.selectionPolish.failed").to_string(),
                        )
                    }
                    Cancelled | Idle => {
                        self.overlay.selection_pending = None;
                        if self.overlay.frame.as_ref().is_some_and(|f| {
                            f.state.selection_polish
                                && !f.leaving
                                && panel::processing(&f.state.phase)
                        }) {
                            self.dismiss_after(0, cx);
                        }
                        return;
                    }
                };
                status.state = phase;
                status.message = Some(text);
                self.present_capsule(status, event.sequence, cx);
            }
            Event::BackendStopping => {
                if let Some(preview) = self.overlay.selection.take() {
                    preview.dismiss(cx);
                }
                self.overlay.close(cx);
            }
            _ => {}
        }
    }

    pub fn preview_capsule(&mut self, cx: &mut Context<Self>) {
        if self.overlay.audio.is_some() || !self.overlay.jobs.is_empty() {
            return;
        }
        let state = State {
            phase: D::Recording,
            recording_ready: true,
            session_id: Some(SessionId::new()),
            ..Default::default()
        };
        self.overlay.preview = true;
        let style = capsule_style(&self.prefs);
        let mut frame = make_frame(payload_with_style(&state, style), 0, &self.prefs);
        frame.interactive = false;
        let caption = self.t("overview.guide.tryDictationTitle");
        let stream = frame.show_transcript && !window_manager::reduced_motion();
        if !stream {
            frame.transcript = caption.to_string();
        }
        let scale = window_manager::effective_capsule_scale(&self.scale);
        self.overlay.epoch += 1;
        self.overlay.owner = state.session_id;
        self.overlay.show(
            frame,
            style,
            scale,
            &self.desktop,
            &self.prefs,
            self.lang,
            cx,
        );
        let epoch = self.overlay.epoch;
        cx.spawn(async move |view, cx| {
            let start = std::time::Instant::now();
            if stream {
                let units: Vec<_> = caption
                    .grapheme_indices(true)
                    .map(|(offset, unit)| offset + unit.len())
                    .collect();
                let chunk = units.len().div_ceil(14).max(1);
                for batch in units.chunks(chunk) {
                    Timer::after(Duration::from_millis(90)).await;
                    let end = batch[batch.len() - 1];
                    if !view
                        .update(cx, |s, cx| {
                            if s.overlay.epoch != epoch || !s.overlay.preview {
                                return false;
                            }
                            if let Some(frame) = s.overlay.frame.as_mut().map(Rc::make_mut) {
                                frame.transcript = caption[..end].to_string();
                            }
                            s.overlay.refresh(s.lang, cx);
                            true
                        })
                        .unwrap_or(false)
                    {
                        return;
                    }
                }
            }
            Timer::after(Duration::from_millis(2700).saturating_sub(start.elapsed())).await;
            let _ = view.update(cx, |s, cx| {
                if s.overlay.epoch == epoch && s.overlay.preview {
                    if let Some(frame) = s.overlay.frame.as_mut().map(Rc::make_mut) {
                        frame.state.phase = "polishing".into();
                        if frame.transcript_style != TranscriptStyle::Aurora {
                            frame.transcript.clear();
                        }
                    }
                    s.overlay.refresh(s.lang, cx);
                }
            });
            Timer::after(Duration::from_millis(1500)).await;
            let _ = view.update(cx, |s, cx| {
                if s.overlay.epoch == epoch && s.overlay.preview {
                    if let Some(frame) = s.overlay.frame.as_mut().map(Rc::make_mut) {
                        frame.state.phase = "completed".into();
                        frame.state.inserted_chars = Some(
                            s.lang.t("overview.guide.tryDictationTitle").chars().count() as u32,
                        );
                    }
                    s.overlay.refresh(s.lang, cx);
                    s.dismiss_after(950, cx);
                }
            });
        })
        .detach();
    }
}

fn project_jobs(frame: &mut Frame, jobs: &[State]) {
    let current = uuid::Uuid::parse_str(&frame.session_id)
        .ok()
        .map(SessionId::from_uuid);
    let mut other = jobs
        .iter()
        .filter(|job| job.session_id.is_some() && job.session_id != current);
    let first = other.next();
    frame.processing_count = usize::from(first.is_some()) + other.count();
    frame.processing_translation = first.is_some_and(|j| j.translation_active);
    frame.processing_session_id = first.and_then(|j| j.session_id).map(|id| id.to_string());
}
#[derive(Default)]
struct PolishedCaption {
    text: TranscriptAccumulator,
    through: u64,
}

impl PolishedCaption {
    fn apply(&mut self, sequence: u64, delta: &openless_core::PolishDelta) -> bool {
        // A non-streaming completion immediately closes the rail. Do not
        // replace the transcript for just one frame in that case.
        if sequence <= self.through || (self.through == 0 && delta.is_final) {
            return false;
        }
        let update = openless_core::TranscriptDelta {
            text: delta.text.clone(),
            offset: delta.offset,
            is_final: delta.is_final,
        };
        if self.text.apply(&update).is_err() {
            return false;
        }
        self.through = sequence;
        true
    }
}

impl Overlay {
    fn caption_tail(&self, frame: &Frame) -> String {
        let polished = self.polish.text.text();
        let text = if frame.state.phase == "polishing" && !polished.is_empty() {
            polished
        } else {
            self.transcript.text()
        };
        transcript_tail(text, rail::tail_limit(frame.transcript_style))
    }
}

impl Workspace {
    fn refresh_caption(&mut self, sequence: u64, cx: &mut Context<Self>) {
        let Some(frame) = self.overlay.frame.as_ref().filter(|f| {
            !f.leaving
                && !f.state.selection_polish
                && !f.state.qa
                && f.show_transcript
                && !f.transcript_hidden
                && matches!(
                    f.state.phase.as_str(),
                    "recording" | "transcribing" | "polishing"
                )
        }) else {
            return;
        };
        let text = self.overlay.caption_tail(frame);
        if frame.transcript != text
            && let Some(frame) = &mut self.overlay.frame
        {
            let frame = Rc::make_mut(frame);
            frame.transcript = text;
            frame.sequence = frame.sequence.max(sequence);
            self.overlay.refresh(self.lang, cx);
        }
    }
}

fn transcript_tail(value: &str, limit: usize) -> String {
    let value = value.trim();
    let start = value
        .grapheme_indices(true)
        .rev()
        .nth(limit.saturating_sub(1))
        .map_or(0, |(i, _)| i);
    let tail = &value[start..];
    if tail.contains('\r') {
        tail.replace("\r\n", "\n").replace(['\r', '\n'], " ")
    } else {
        tail.replace('\n', " ")
    }
}

pub(crate) struct Preview {
    waveform: openless_capsule::motion::Waveform,
    siri: siri::SiriState,
    start: std::time::Instant,
    aurora: Cell<bool>,
    style: Cell<CapsuleStyle>,
    rendered_style: CapsuleStyle,
}

impl Preview {
    pub fn new() -> Self {
        Self {
            start: std::time::Instant::now(),
            waveform: Default::default(),
            siri: Default::default(),
            aurora: Cell::new(false),
            style: Cell::new(CapsuleStyle::Classic),
            rendered_style: CapsuleStyle::Classic,
        }
    }

    pub fn set_aurora(&self, aurora: bool) {
        self.aurora.set(aurora);
    }

    pub fn set_style(&self, style: CapsuleStyle) {
        self.style.set(normalize_style(style));
    }
}

impl Render for Preview {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::widgets::{col, dp, row};
        use openless_capsule::Action;
        let style = self.style.get();
        if self.rendered_style != style {
            self.rendered_style = style;
            self.start = std::time::Instant::now();
            self.waveform = Default::default();
            self.siri.reset();
        }
        let reduced = window_manager::reduced_motion();
        let time = self.start.elapsed().as_secs_f64().min(2.);
        if !reduced && time < 2. && w.is_window_active() {
            w.request_animation_frame();
        }
        let preview_scale = (f32::from(w.rem_size()) / 16.).clamp(0.75, 1.25);
        let metrics = CapsuleMetrics::for_scale(preview_scale);
        let p = crate::widgets::Palette::new(gpui_component::Theme::global(cx).is_dark());
        let mini_aurora = self.aurora.get().then(|| {
            let (_, violet, _, border_alpha) = rail::aurora_colors(p.dark);
            let mini_w = (132. * preview_scale).round();
            let mini_h = (18. * preview_scale).round().max(14.);
            div()
                .relative()
                .w(px(mini_w))
                .h(px(mini_h))
                .rounded_full()
                .overflow_hidden()
                .border_1()
                .border_color(white().opacity(border_alpha))
                .shadow(vec![BoxShadow {
                    offset: point(px(0.), px(2.)),
                    blur_radius: px(10.),
                    spread_radius: px(-2.),
                    color: violet.opacity(if p.dark { 0.42 } else { 0.28 }),
                }])
                .child(rail::aurora_gradient_halves(p.dark, mini_w * 0.5))
        });
        let pill = if style == CapsuleStyle::Siri {
            let level = if reduced || time >= 2. {
                0.24
            } else {
                0.24 + 0.14 * (time * 3.8).sin() as f32
            };
            let sample = self
                .siri
                .step(time, level, true, false, false, reduced || time >= 2.);
            let inset = metrics.siri_button_inset;
            let content = div()
                .relative()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    row()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(inset))
                        .child(siri::control_face(false, p.dark, metrics).0),
                )
                .child(siri::waveform(sample, p.dark, metrics))
                .child(
                    row()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right(px(inset))
                        .child(siri::control_face(true, p.dark, metrics).0),
                );
            siri::pill_surface(
                metrics.siri_recording_width,
                sample,
                siri::SiriMood::Active,
                p.dark,
                metrics,
                content,
            )
        } else {
            panel::pill_surface(metrics.classic_recording_width, p, metrics)
                .child(
                    row()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(metrics.button_inset))
                        .child(panel::control_face(Action::Cancel, p, metrics).0),
                )
                .child(draw::waveform(
                    self.waveform.heights(time, 0.2, true, reduced),
                    panel::wave_ink(p),
                    metrics,
                ))
                .child(
                    row()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right(px(metrics.button_inset))
                        .child(panel::control_face(Action::Confirm, p, metrics).0),
                )
        };
        row()
            .id("recording-sample")
            .w(dp(256.))
            .max_w_full()
            .h(dp(86.))
            .rounded(dp(20.))
            .bg(p.surface)
            .justify_center()
            .overflow_hidden()
            .on_hover(cx.listener(|s, on, _, cx| {
                if *on {
                    s.start = std::time::Instant::now();
                    s.waveform = Default::default();
                    s.siri.reset();
                    cx.notify();
                }
            }))
            .child(
                col()
                    .items_center()
                    .gap(px((8. * preview_scale).round().max(6.)))
                    .children(mini_aurora)
                    .child(pill),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        capsule_style, make_frame, normalize_style, payload, payload_with_style, uses_aurora_stage,
    };
    use openless_core::{
        CapsuleStyle, CapsuleTranscriptStyle, DictationStateSnapshot as State, UserPreferences,
    };

    #[test]
    fn dictation_failures_show_recovery_copy_instead_of_backend_identifiers() {
        for &(code, _) in crate::locale::LANGUAGES {
            let lang = crate::locale::Language::new(code);
            for reason in [
                "Platform",
                "insertFailed",
                "insertAccessRequired",
                "insertTargetChanged",
                "insertClipboardProtected",
                "insertOutcomeUnknown",
            ] {
                let label = super::failure_message(lang, Some(reason));
                assert!(
                    !label.is_empty() && !label.contains(reason) && !label.starts_with("desktop.")
                );
            }
            assert_ne!(
                super::failure_message(lang, Some("insertFailed")),
                super::failure_message(lang, Some("insertOutcomeUnknown"))
            );
        }
    }

    #[test]
    fn capsule_style_reads_prefs_and_normalizes_legacy_typeless() {
        let mut prefs = UserPreferences::default();
        assert_eq!(capsule_style(&prefs), CapsuleStyle::Classic);
        assert_eq!(
            payload_with_style(&State::default(), capsule_style(&prefs)).capsule_style,
            CapsuleStyle::Classic
        );

        prefs.capsule_style = CapsuleStyle::Siri;
        assert_eq!(capsule_style(&prefs), CapsuleStyle::Siri);
        assert_eq!(
            payload_with_style(&State::default(), capsule_style(&prefs)).capsule_style,
            CapsuleStyle::Siri
        );

        assert_eq!(
            normalize_style(CapsuleStyle::Typeless),
            CapsuleStyle::Classic
        );
    }

    #[test]
    fn aurora_stage_is_gated_on_aurora_style_and_enabled_transcript() {
        let mut prefs = UserPreferences {
            capsule_transcript_style: CapsuleTranscriptStyle::Aurora,
            capsule_transcript_enabled: true,
            ..Default::default()
        };
        let frame = make_frame(payload(&State::default()), 1, &prefs);
        assert!(uses_aurora_stage(&frame));

        let mut selection = payload(&State::default());
        selection.selection_polish = true;
        let selection_frame = make_frame(selection, 2, &prefs);
        assert!(!selection_frame.show_transcript);
        assert!(!uses_aurora_stage(&selection_frame));

        prefs.capsule_transcript_enabled = false;
        let disabled_frame = make_frame(payload(&State::default()), 3, &prefs);
        assert!(!uses_aurora_stage(&disabled_frame));

        prefs.capsule_transcript_enabled = true;
        prefs.capsule_transcript_style = CapsuleTranscriptStyle::Default;
        let default_frame = make_frame(payload(&State::default()), 4, &prefs);
        assert!(!uses_aurora_stage(&default_frame));
    }

    #[test]
    fn polish_caption_accepts_unicode_revisions_and_ignores_duplicate_or_missing_chunks() {
        let mut caption = super::PolishedCaption::default();
        let delta = |offset, text: &str, is_final| openless_core::PolishDelta {
            offset,
            text: text.into(),
            is_final,
        };
        assert!(!caption.apply(1, &delta(0, "one shot", true)));
        assert!(!caption.apply(2, &delta(20, "gap", false)));
        assert!(caption.apply(3, &delta(0, "你好", false)));
        assert!(caption.apply(4, &delta(2, "🌙", false)));
        assert_eq!(caption.text.text(), "你好🌙");
        assert!(!caption.apply(4, &delta(0, "duplicate", false)));
        assert!(caption.apply(5, &delta(1, "们好", false)));
        assert_eq!(caption.text.text(), "你们好");
        assert!(caption.apply(6, &delta(0, "完成", true)));
        assert_eq!(caption.text.text(), "完成");
    }

    #[test]
    fn startup_ignores_stale_levels_until_pcm_even_if_the_provider_is_still_connecting() {
        for phase in [super::D::Starting, super::D::Recording] {
            let mut state = State {
                phase,
                level: 0.75,
                recording_ready: false,
                ..Default::default()
            };
            let idle = make_frame(payload(&state), 1, &UserPreferences::default());
            assert_eq!(idle.state.phase, "recording");
            assert!(idle.state.warming && idle.interactive);
            assert_eq!(idle.state.audio_level, Some(0.));
            state.recording_ready = true;
            let live = make_frame(payload(&state), 2, &UserPreferences::default());
            assert!(!live.state.warming && live.interactive);
            assert_eq!(live.state.audio_level, Some(0.75));
        }
    }

    #[test]
    fn starting_queries_are_deferred_until_recording_is_ready() {
        use openless_core::DictationPhase as D;
        let audio_before_provider_ready = payload(&State {
            phase: D::Starting,
            recording_ready: true,
            level: 0.0,
            ..Default::default()
        });
        assert!(!audio_before_provider_ready.warming);
        assert_eq!(audio_before_provider_ready.state, super::Phase::Recording);

        let starting = payload(&State {
            phase: D::Starting,
            ..Default::default()
        });
        assert!(super::should_skip_starting_queries(
            starting.state,
            starting.warming
        ));

        let unready = payload(&State {
            phase: D::Recording,
            recording_ready: false,
            ..Default::default()
        });
        assert!(super::should_skip_starting_queries(
            unready.state,
            unready.warming
        ));

        let ready = payload(&State {
            phase: D::Recording,
            recording_ready: true,
            ..Default::default()
        });
        assert!(!super::should_skip_starting_queries(
            ready.state,
            ready.warming
        ));

        let transcribing = payload(&State {
            phase: D::Transcribing,
            ..Default::default()
        });
        assert!(!super::should_skip_starting_queries(
            transcribing.state,
            transcribing.warming
        ));
    }

    #[test]
    fn live_capsule_sequence_is_preserved_across_locale_and_zoom_sync() {
        use openless_capsule::{CapsulePopupState, Frame, ThemeMode, TranscriptStyle};

        let existing = Frame {
            session_id: "sess-1".into(),
            sequence: 42,
            state: CapsulePopupState {
                phase: "recording".into(),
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
            leaving: false,
            interactive: true,
        };
        assert_eq!(
            super::preserve_live_sequence(Some(&existing), Some("sess-1"), 0, true),
            42
        );
        assert_eq!(
            super::preserve_live_sequence(Some(&existing), Some("sess-1"), 10, true),
            42
        );
        assert_eq!(
            super::preserve_live_sequence(Some(&existing), Some("sess-1"), 45, true),
            45
        );
        // A different live session never inherits the preview sentinel `0` on sync.
        assert_eq!(
            super::preserve_live_sequence(Some(&existing), Some("sess-2"), 0, true),
            1
        );
        assert_eq!(
            super::preserve_live_sequence(None, Some("sess-2"), 0, true),
            1
        );
        // Preview/direct callers without `allow_floor_one` keep `0` when no prior frame matches.
        assert_eq!(
            super::preserve_live_sequence(None, Some("sess-preview"), 0, false),
            0
        );
    }

    #[test]
    fn parking_policy_limits_reuse_to_single_macos_dictation_panel() {
        assert!(super::should_park_overlay(true, true, false, false, 1));
        assert!(!super::should_park_overlay(false, true, false, false, 1));
        assert!(!super::should_park_overlay(true, false, false, false, 1));
        assert!(!super::should_park_overlay(true, true, true, false, 1));
        assert!(!super::should_park_overlay(true, true, false, true, 1));
        assert!(!super::should_park_overlay(true, true, false, false, 0));
        assert!(!super::should_park_overlay(true, true, false, false, 2));
    }

    #[test]
    fn empty_transcript_is_excluded_from_inbox_while_real_errors_report() {
        assert!(!super::should_report_failure_in_inbox(Some("empty_transcript")));
        assert!(super::should_report_failure_in_inbox(Some("insertFailed")));
        assert!(super::should_report_failure_in_inbox(Some("Platform")));
        assert!(super::should_report_failure_in_inbox(None));
    }

    #[test]
    fn background_polish_fallback_notifies_only_when_not_foreground_owner() {
        use openless_core::{SessionId, types::InsertStatus};
        let owner = SessionId::new();
        let earlier = SessionId::new();

        assert!(super::should_notify_background_polish_fallback(
            earlier,
            Some(owner),
            true,
        ));
        assert!(super::should_notify_background_polish_fallback(
            earlier, None, true,
        ));
        assert!(!super::should_notify_background_polish_fallback(
            owner,
            Some(owner),
            true,
        ));
        assert!(!super::should_notify_background_polish_fallback(
            earlier,
            Some(owner),
            false,
        ));

        for &(code, _) in crate::locale::LANGUAGES {
            let lang = crate::locale::Language::new(code);
            let title = lang.t("desktop.polishFallbackTitle");
            assert!(!title.is_empty() && !title.starts_with("desktop."));
            for status in [
                InsertStatus::Inserted,
                InsertStatus::PasteSent,
                InsertStatus::CopiedFallback,
                InsertStatus::NotRequested,
            ] {
                let summary = super::polish_fallback_summary(lang, &status, None);
                assert!(!summary.is_empty() && !summary.starts_with("capsule."));
            }
        }

        let recovery_key = format!("dictation-{earlier}");
        let polish_key = super::polish_fallback_notification_key(earlier);
        assert_ne!(polish_key, recovery_key);
        assert!(polish_key.contains(&earlier.to_string()));
    }
}
