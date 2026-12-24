mod auxiliary;
mod cards;
mod control;
mod draw;
pub(crate) mod panel;
pub(crate) mod platform;
mod rail;
mod regions;
mod selection;
mod transition;
#[cfg(target_os = "linux")]
mod window_recovery;
pub(crate) use platform::{reduced_motion, transitions_disabled};

use crate::{Desktop, locale::Language, shell::Workspace};
use gpui::{prelude::*, *};
use openless_capsule::{CapsulePopupState, Frame, ThemeMode, TranscriptStyle, style_menu};
use openless_core::{
    BackendEvent, BackendEventKind as Event, CapsuleDisplayMode, CapsulePayload,
    CapsuleState as Phase, CapsuleStyle, CapsuleTranscriptStyle, DictationPhase as D,
    DictationStateSnapshot as State, SessionId, UserPreferences, events::RecordingControlAction,
    types::TranscriptAccumulator,
};
use panel::Panel;
use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;

const STAGE_WIDTH: f32 = 460.;
const INCOMPLETE_WINDOW_RETRY: Duration = Duration::from_millis(1_000);

fn capsule_windows_complete(windows: usize, screens: usize) -> bool {
    windows > 0 && windows == screens
}

fn terminal_capsule_phase(phase: &str) -> bool {
    matches!(phase, "completed" | "error" | "cancelled")
}

pub(crate) fn display_mode(prefs: &UserPreferences) -> CapsuleDisplayMode {
    prefs
        .capsule_display_mode_v2
        .unwrap_or(prefs.capsule_display_mode)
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
    cards: cards::Cards,
    selection: Option<selection::Preview>,
    selection_request: u64,
    pub(crate) selection_inflight: u32,
    selection_pending: Option<SessionId>,
    windows: Vec<WindowHandle<Panel>>,
    window_retry: Option<Instant>,
    window_retry_scheduled: Option<Instant>,
    owner: Option<SessionId>,
    audio: Option<SessionId>,
    #[cfg(target_os = "linux")]
    cue_session: Option<SessionId>,
    frame: Option<Rc<Frame>>,
    screens: Vec<(DisplayId, Bounds<Pixels>)>,
    display_mode: Option<CapsuleDisplayMode>,
    aurora_stage: Option<bool>,
    language: &'static str,
    meter: Rc<Cell<f32>>,
    transcript: TranscriptAccumulator,
    #[cfg(target_os = "linux")]
    local_caption: LocalCaption,
    transcript_through: u64,
    caption_hidden: Option<SessionId>,
    jobs: Vec<State>,
    epoch: u64,
    preview: bool,
    /// Linux: session currently being polled for the host's dispatched flag
    /// while its phase is Inserting (verification still pending).
    #[cfg(target_os = "linux")]
    insertion_poll: Option<SessionId>,
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct LocalCaption {
    offline: String,
    polish: TranscriptAccumulator,
}

#[cfg(target_os = "linux")]
impl LocalCaption {
    fn text<'a>(&'a self, transcript: &'a str, polishing: bool) -> &'a str {
        if polishing && !self.polish.text().is_empty() {
            self.polish.text()
        } else if !transcript.is_empty() {
            transcript
        } else {
            &self.offline
        }
    }

    fn apply(&mut self, delta: &openless_core::PolishDelta) -> bool {
        self.polish
            .apply(&openless_core::TranscriptDelta {
                offset: delta.offset,
                text: delta.text.clone(),
                is_final: delta.is_final,
            })
            .is_ok()
    }
}

#[cfg(target_os = "linux")]
fn take_start_cue(last: &mut Option<SessionId>, session: Option<SessionId>, phase: D) -> bool {
    if phase != D::Recording || session.is_none() || session == *last {
        return false;
    }
    *last = session;
    true
}

impl Overlay {
    pub(crate) fn dismiss_picker(&self, id: SessionId, cx: &mut App) -> bool {
        let mut consumed = false;
        for window in &self.windows {
            consumed |= window
                .update(cx, |panel, _, cx| panel.dismiss_picker(id, cx))
                .unwrap_or(false);
        }
        consumed
    }

    pub(crate) fn style_menu_event(&self, event: style_menu::Event, cx: &mut App) {
        if let Some(window) = self.windows.first() {
            let _ = window.update(cx, |panel, _, cx| match event {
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
    fn close(&mut self, cx: &mut App) {
        style_menu::refresh();
        for handle in self.windows.drain(..) {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
        self.owner = None;
        self.caption_hidden = None;
        self.frame = None;
        self.screens.clear();
        self.window_retry = None;
        self.window_retry_scheduled = None;
        self.display_mode = None;
        self.aurora_stage = None;
        self.meter.set(0.);
        self.preview = false;
        self.transcript = TranscriptAccumulator::default();
        #[cfg(target_os = "linux")]
        {
            self.local_caption = LocalCaption::default();
        }
        self.transcript_through = 0;
        #[cfg(target_os = "linux")]
        {
            self.insertion_poll = None;
        }
    }
    fn show(
        &mut self,
        frame: Frame,
        desktop: &Arc<Desktop>,
        prefs: &UserPreferences,
        lang: Language,
        cx: &mut App,
    ) {
        let mode = display_mode(prefs);
        let switched = self
            .frame
            .as_ref()
            .is_none_or(|old| old.session_id != frame.session_id);
        let aurora = uses_aurora_stage(&frame);
        let incomplete_at_entry = !capsule_windows_complete(self.windows.len(), self.screens.len());
        let incomplete_retry_due = incomplete_at_entry
            && self
                .window_retry
                .is_none_or(|at| at.elapsed() >= INCOMPLETE_WINDOW_RETRY);
        // A terminal frame is usually the last event a short session ever
        // sends; never let the incomplete-window throttle suppress its only
        // chance to (re)create a fully lost window set.
        let force_recreate = terminal_capsule_phase(&frame.state.phase) && self.windows.is_empty();
        let relocated = switched
            || self.display_mode != Some(mode)
            || self.aurora_stage != Some(aurora)
            || (incomplete_at_entry && incomplete_retry_due)
            || self.windows.is_empty()
            || force_recreate;
        let screens = relocated.then(|| {
            platform::targets(mode, cx)
                .into_iter()
                .map(|display| (display.id(), platform::work_area(display.as_ref())))
                .collect::<Vec<_>>()
        });
        let redraw = self.aurora_stage != Some(aurora)
            || incomplete_retry_due
            || force_recreate
            || screens.as_ref().is_some_and(|s| s != &self.screens);
        let throttled_incomplete =
            incomplete_at_entry && !incomplete_retry_due && !switched && !force_recreate;
        if redraw {
            log::info!(
                "[capsule] reconcile phase={} session={} desired=true windows={} target_screens={} compositor={} display_mode={:?} has_frame={} incomplete={} retry_due={}",
                frame.state.phase,
                frame.session_id,
                self.windows.len(),
                screens.as_ref().map_or(self.screens.len(), Vec::len),
                cx.compositor_name(),
                mode,
                self.frame.is_some(),
                incomplete_at_entry,
                incomplete_retry_due
            );
        }
        self.display_mode = Some(mode);
        self.aurora_stage = Some(aurora);
        self.language = lang.code;
        self.meter.set(frame.state.audio_level.unwrap_or_default());
        let frame = Rc::new(frame);
        if throttled_incomplete {
            for window in &self.windows {
                let _ = window.update(cx, |panel, _, cx| {
                    panel.present(frame.clone(), lang);
                    cx.notify();
                });
            }
            self.frame = Some(frame);
            self.pending_picker(cx);
            return;
        }
        if redraw {
            if let Some(screens) = screens {
                self.screens = screens
            }
            for handle in self.windows.drain(..) {
                let _ = handle.update(cx, |_, w, _| w.remove_window());
            }
            let height = if aurora { rail::AURORA_STAGE_HEIGHT } else { 172. };
            for (display, screen) in self.screens.iter().copied() {
                let width = if aurora {
                    px(rail::aurora_stage_width(f32::from(screen.size.width)))
                } else {
                    px(STAGE_WIDTH).min(screen.size.width)
                };
                let origin = point(
                    screen.origin.x + (screen.size.width - width) * 0.5,
                    screen.bottom() - px(height),
                );
                let options = WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        origin,
                        size(width, px(height)),
                    ))),
                    titlebar: None,
                    kind: WindowKind::PopUp,
                    #[cfg(target_os = "linux")]
                    window_decorations: Some(WindowDecorations::Client),
                    focus: false,
                    show: !cfg!(windows),
                    is_movable: false,
                    is_resizable: false,
                    is_minimizable: false,
                    display_id: Some(display),
                    window_background: WindowBackgroundAppearance::Transparent,
                    app_id: Some(crate::WINDOW_APP_ID.into()),
                    ..Default::default()
                };
                match cx.open_window(options, |window, cx| {
                    platform::prepare(window, display, size(width, px(height)), None, cx);
                    cx.new(|_| Panel::new(desktop.clone(), frame.clone(), lang, self.meter.clone()))
                }) {
                    Ok(handle) => {
                        log::info!(
                            "[capsule] window created target_screen={display:?} compositor={} bounds={}x{} origin={}x{} focus=false kind=PopUp",
                            cx.compositor_name(),
                            f32::from(width).round() as i32,
                            height.round() as i32,
                            f32::from(origin.x).round() as i32,
                            f32::from(origin.y).round() as i32
                        );
                        self.windows.push(handle)
                    }
                    Err(err) => log::warn!(
                        "[capsule] window create failed phase={} session={} target_screen={display:?}: {err}",
                        frame.state.phase,
                        frame.session_id
                    ),
                }
            }
            if capsule_windows_complete(self.windows.len(), self.screens.len()) {
                self.window_retry = None;
                self.window_retry_scheduled = None;
            } else if incomplete_retry_due || force_recreate {
                self.window_retry = Some(Instant::now());
            } else if self.window_retry.is_none() {
                // Stamp a fresh shortfall now; silent meter events inside the
                // interval stay on the fast path, the first one after it
                // rebuilds exactly once via show().
                self.window_retry = Some(Instant::now());
            }
        } else {
            #[cfg(windows)]
            let mut screens = self.screens.iter();
            let mut lost_handle = false;
            self.windows.retain(|win| {
                #[cfg(windows)]
                let screen = screens.next();
                let updated = win.update(cx, |panel, _w, cx| {
                    #[cfg(windows)]
                    if switched && let Some((display, _)) = screen {
                        platform::reposition(_w, *display, cx);
                    }
                    panel.present(frame.clone(), lang);
                    cx.notify();
                });
                if let Err(error) = updated {
                    lost_handle = true;
                    log::warn!(
                        "[capsule] window update failed phase={} session={} handle will be recreated: {error}",
                        frame.state.phase,
                        frame.session_id
                    );
                    false
                } else {
                    true
                }
            });
            if lost_handle {
                self.frame = Some(frame.clone());
                self.show((*frame).clone(), desktop, prefs, lang, cx);
                return;
            }
        }
        self.frame = Some(frame);
        self.pending_picker(cx);
    }
    fn refresh(&mut self, l: Language, cx: &mut App) {
        if let Some(frame) = &self.frame {
            for handle in &self.windows {
                let _ = handle.update(cx, |panel, _, cx| {
                    panel.present(frame.clone(), l);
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
    CapsulePayload {
        state: phase(state.phase),
        session_id: state.session_id.map(|id| id.to_string()),
        level: state.level,
        elapsed_ms: state.elapsed_ms,
        // Inserting has no distinct CapsuleState; carry a sentinel that
        // present_capsule localizes instead of showing "thinking".
        message: (state.phase == D::Inserting)
            .then(|| "__capsule_inserting__".to_string())
            .or_else(|| state.message.clone()),
        warming: state.phase == D::Starting
            || state.phase == D::Recording && !state.recording_ready,
        operating: false,
        selection_polish: false,
        qa: false,
        capsule_style: CapsuleStyle::Classic,
        inserted_chars: None,
        style_pack_id: state.style_pack_id.clone(),
        style_pack_name: state.style_pack_name.clone(),
        skip_auto_style: state.skip_auto_style,
        translation: state.translation_active,
        reference_count: 0,
        reference_notice: None,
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
        style_pack_id: (!payload.selection_polish).then_some(payload.style_pack_id).flatten(),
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
                if s.overlay.epoch == epoch {
                    s.overlay.close(cx)
                }
            });
        })
        .detach();
    }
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
        if frame.leaving
            || current.phase != "recording"
            || current.selection_polish
            || current.qa
            || current.warming != (state.phase == D::Starting || !state.recording_ready)
            || current.translation_active != state.translation_active
            || current.skip_auto_style != state.skip_auto_style
            || current.style_pack_id != state.style_pack_id
            || current.style_pack_name != state.style_pack_name
            || current.text != state.message.as_deref().unwrap_or("")
            || frame.show_transcript != self.prefs.capsule_transcript_enabled
            || frame.transcript_font_size != transcript_size(&self.prefs)
            || frame.transcript_style != transcript_style(&self.prefs)
            || overlay.display_mode != Some(display_mode(&self.prefs))
        {
            return false;
        }
        let incomplete = !capsule_windows_complete(overlay.windows.len(), overlay.screens.len());
        let retry_due = overlay
            .window_retry
            .is_none_or(|at| at.elapsed() >= INCOMPLETE_WINDOW_RETRY);
        if incomplete && retry_due {
            return false;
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
        #[cfg(target_os = "linux")]
        self.schedule_window_recovery(cx);
        true
    }

    // Linux only: invalid handles can surface on any path (meter, transcript,
    // completed, focus-triggered reconcile). Prune before present/show so a
    // dead set is rebuilt instead of being updated into the void.
    #[cfg(target_os = "linux")]
    fn validate_capsule_windows(&mut self, cx: &mut App) -> bool {
        let overlay = &mut self.overlay;
        if overlay.preview || overlay.frame.is_none() || overlay.windows.is_empty() {
            return false;
        }
        window_recovery::validate_meter_windows(&mut overlay.windows, false, |handle, _| {
            handle.update(cx, |_, _, _| {}).is_ok()
        })
    }

    #[cfg(target_os = "linux")]
    fn schedule_window_recovery(&mut self, cx: &mut Context<Self>) {
        let overlay = &mut self.overlay;
        if overlay.preview
            || overlay.frame.is_none()
            || overlay.frame.as_ref().is_some_and(|f| f.leaving)
        {
            return;
        }
        let incomplete = !capsule_windows_complete(overlay.windows.len(), overlay.screens.len());
        // A topology revalidation stamp on a complete set needs no timer;
        // only a genuinely incomplete set retries.
        if !incomplete {
            return;
        }
        let Some(stamp) = overlay.window_retry else {
            return;
        };
        if overlay.window_retry_scheduled == Some(stamp) {
            return;
        }
        overlay.window_retry_scheduled = Some(stamp);
        let delay = INCOMPLETE_WINDOW_RETRY.saturating_sub(stamp.elapsed());
        let view = cx.weak_entity();
        cx.spawn(async move |view, cx| {
            if !delay.is_zero() {
                Timer::after(delay).await;
            }
            let _ = view.update(cx, |s, cx| {
                let retry = {
                    let overlay = &mut s.overlay;
                    let still_incomplete =
                        !capsule_windows_complete(overlay.windows.len(), overlay.screens.len());
                    let stamp_current = overlay.window_retry == Some(stamp);
                    overlay.window_retry_scheduled = None;
                    if overlay.preview
                        || !still_incomplete
                        || !stamp_current
                        || overlay.frame.is_none()
                        || overlay.frame.as_ref().is_some_and(|f| f.leaving)
                    {
                        None
                    } else {
                        overlay.frame.clone().map(|frame| {
                            log::info!(
                                "[capsule] deferred window recovery session={:?} windows={}",
                                overlay.owner,
                                overlay.windows.len()
                            );
                            (*frame).clone()
                        })
                    }
                };
                if let Some(frame) = retry {
                    s.overlay.show(frame, &s.desktop, &s.prefs, s.lang, cx);
                }
            });
        })
        .detach();
    }

    fn check_capsule_windows(&mut self, cx: &mut App) {
        let overlay = &mut self.overlay;
        if overlay.preview || overlay.frame.is_none() {
            return;
        }
        // No stored topology and no windows: nothing was ever attempted (or
        // close() ran); leave creation to the next present event. An empty
        // set with stored screens (failed first creation, lost handles)
        // falls through to the throttled revalidation below.
        if overlay.windows.is_empty() && overlay.screens.is_empty() {
            return;
        }
        let complete = capsule_windows_complete(overlay.windows.len(), overlay.screens.len());
        let retry_due = overlay
            .window_retry
            .is_none_or(|at| at.elapsed() >= INCOMPLETE_WINDOW_RETRY);
        if complete && !retry_due {
            return;
        }
        if !complete && !retry_due {
            return;
        }
        let current_targets = platform::targets(display_mode(&self.prefs), cx)
            .iter()
            .map(|display| display.id())
            .collect::<Vec<_>>();
        let stored_targets = overlay
            .screens
            .iter()
            .map(|(display, _)| *display)
            .collect::<Vec<_>>();
        if complete && current_targets == stored_targets {
            // Stamp the check so steady-state meter events do not re-query
            // display targets every tick; revalidated after the interval.
            overlay.window_retry = Some(Instant::now());
            return;
        }
        if complete {
            // Target topology changed under a complete set: drop the stale
            // capture and let show() rebuild against current targets.
            overlay.screens.clear();
            overlay.window_retry = None;
        } else if !retry_due {
            return;
        }
        if let Some(frame) = overlay.frame.clone() {
            overlay.show((*frame).clone(), &self.desktop, &self.prefs, self.lang, cx);
        }
    }

    fn set_meter(&mut self, level: f32, cx: &mut Context<Self>) {
        let overlay = &mut self.overlay;
        let level = if level.is_finite() {
            level.clamp(0., 1.)
        } else {
            0.
        };
        let level_changed = overlay.meter.replace(level) != level;
        #[cfg(target_os = "linux")]
        {
            // Validate even at a steady meter level so a lost native surface cannot
            // leave the meter-only path short-circuiting capsule reconciliation.
            let lost_handle = window_recovery::validate_meter_windows(
                &mut overlay.windows,
                level_changed,
                |handle, level_changed| {
                    let valid = handle
                        .update(cx, |panel, _, cx| {
                            if level_changed {
                                panel.request_level(cx);
                            }
                        })
                        .is_ok();
                    if !valid {
                        log::warn!(
                            "[capsule] meter update lost window handle session={:?}",
                            overlay.owner
                        );
                    }
                    valid
                },
            );
            if lost_handle {
                // Handle loss has no creation attempt behind it: make the
                // next show() past the throttle instead of waiting out a
                // stamp left by an unrelated shortfall.
                overlay.window_retry = None;
                overlay.window_retry_scheduled = None;
                if let Some(frame) = overlay.frame.clone() {
                    log::info!(
                        "[capsule] recreating capsule after meter handle loss session={:?}",
                        overlay.owner
                    );
                    overlay.show((*frame).clone(), &self.desktop, &self.prefs, self.lang, cx);
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        if level_changed {
            overlay.windows.retain(|handle| {
                handle
                    .update(cx, |panel, _, cx| panel.request_level(cx))
                    .is_ok()
            });
        }
        self.check_capsule_windows(cx);
    }

    fn present_capsule(&mut self, mut payload: CapsulePayload, seq: u64, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        if payload.message.as_deref() == Some("__capsule_inserting__") {
            // Only the host flag bound to this exact session may upgrade
            // "正在插入…" to "正在确认上屏…" (checking insertion); never infer sent from phase alone.
            let dispatched = payload.session_id.as_deref().and_then(|s| {
                uuid::Uuid::parse_str(s).ok().map(SessionId::from_uuid)
            }).is_some_and(|id| self.desktop.platform.insertion_sent(id));
            payload.message = Some(self.t(if dispatched {
                "desktop.linuxInsertionDispatched"
            } else {
                "desktop.capsuleInserting"
            }).to_string());
            // Start polling on the first Inserting frame: the host flag is
            // set only after the real finish returns, which may land after
            // this frame. The poll re-checks the exact session id.
            if let Some(id) = payload.session_id.as_deref().and_then(|s| {
                    uuid::Uuid::parse_str(s).ok().map(SessionId::from_uuid)
                })
            {
                self.start_insertion_sent_poll(id, seq, cx);
            }
        }
        #[cfg(not(target_os = "linux"))]
        if payload.message.as_deref() == Some("__capsule_inserting__") {
            payload.message = Some(self.t("desktop.capsuleInserting").to_string());
        }
        if !self.prefs.show_capsule && !self.overlay.preview && !payload.selection_polish {
            if payload.state == Phase::Error {
                let body = payload
                    .message
                    .clone()
                    .filter(|m| !m.trim().is_empty())
                    .map(SharedString::from)
                    .unwrap_or_else(|| self.t("capsule.error"));
                let spec = crate::notifications::NotificationSpec::new(
                    self.t("desktop.dictationFailedTitle"),
                    body,
                    crate::notifications::NotifKind::Error,
                )
                .action(crate::notifications::NotifAction::primary(
                    self.t("desktop.viewHistory"),
                    std::rc::Rc::new(|s, _, cx| s.go(crate::shell::Page::History, cx)),
                ));
                self.notify(spec, cx);
            }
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
        if !selection_notice {
            let needs_seed = session != self.overlay.owner
                || self
                    .overlay
                    .frame
                    .as_ref()
                    .is_none_or(|f| !f.show_transcript);
            if session != self.overlay.owner {
                self.overlay.transcript = TranscriptAccumulator::default();
                #[cfg(target_os = "linux")]
                {
                    self.overlay.local_caption = LocalCaption::default();
                }
                self.overlay.transcript_through = 0;
                self.overlay.owner = session;
            }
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
                && let Some(id) = session
            {
                (payload.reference_count, payload.reference_notice) =
                    self.desktop.platform.reference_feedback(id);
            }
        }
        #[cfg(target_os = "linux")]
        if !matches!(payload.message.as_deref(), Some("__capsule_inserting__")) {
            // Any non-Inserting payload ends the verification wait; drop the
            // poll so it cannot flip a later (e.g. terminal Done) frame. The
            // poll also re-checks owner/frame identity on every tick.
            self.overlay.insertion_poll = None;
        }
        let mut frame = make_frame(payload, seq, &self.prefs);
        if !selection_notice {
            if frame.state.translation_active {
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
                let caption = self.overlay.transcript.text();
                #[cfg(target_os = "linux")]
                let caption = self
                    .overlay
                    .local_caption
                    .text(caption, state == Phase::Polishing);
                frame.transcript =
                    transcript_tail(caption, rail::tail_limit(frame.transcript_style));
            }
            project_jobs(&mut frame, &self.overlay.jobs);
        }
        #[cfg(target_os = "linux")]
        if self.validate_capsule_windows(cx) {
            // The probe found dead handles; force the recreate below past
            // the incomplete-window throttle.
            self.overlay.window_retry = None;
            self.overlay.window_retry_scheduled = None;
        }
        self.overlay.epoch += 1;
        self.overlay
            .show(frame, &self.desktop, &self.prefs, self.lang, cx);
        #[cfg(target_os = "linux")]
        self.schedule_window_recovery(cx);
        match state {
            Phase::Error => self.dismiss_after(3200, cx),
            Phase::Done => self.dismiss_after(2500, cx),
            Phase::Cancelled if selection_notice && has_message => self.dismiss_after(2500, cx),
            Phase::Cancelled => self.dismiss_after(0, cx),
            _ => {}
        }
    }

    /// Short poll for the host dispatched flag during Inserting. Fires
    /// `present_capsule` once the flag appears (or the deadline passes) so
    /// the capsule flips 正在插入… → 正在确认上屏… (checking insertion) without waiting for verification.
    /// Bound to the exact session; a newer session or owner change aborts it.
    #[cfg(target_os = "linux")]
    fn start_insertion_sent_poll(&mut self, id: SessionId, seq: u64, cx: &mut Context<Self>) {
        if self.overlay.insertion_poll == Some(id) {
            return;
        }
        self.overlay.insertion_poll = Some(id);
        cx.spawn(async move |view, cx| {
            for _ in 0..30 {
                Timer::after(Duration::from_millis(50)).await;
                let hit = view.update(cx, |s, cx| {
                    if s.overlay.insertion_poll != Some(id)
                        || s.overlay.owner != Some(id)
                        || s.overlay.preview
                        || s.overlay.frame.as_ref().is_none_or(|f| {
                            f.leaving || f.session_id != id.to_string()
                        })
                    {
                        return true; // abort: superseded / gone
                    }
                    if s.desktop.platform.insertion_sent(id) {
                        let mut p = payload(&State::default());
                        p.state = Phase::Polishing;
                        p.session_id = Some(id.to_string());
                        p.message = Some("__capsule_inserting__".to_string());
                        s.present_capsule(p, seq, cx);
                        return true; // shown; present already re-polls idempotently
                    }
                    false
                }).unwrap_or(true);
                if hit {
                    break;
                }
            }
            let _ = view.update(cx, |s, cx| {
                if s.overlay.insertion_poll == Some(id) {
                    s.overlay.insertion_poll = None;
                }
            });
        }).detach();
    }

    #[cfg(target_os = "linux")]
    fn refresh_local_caption(&mut self, sequence: u64, cx: &mut Context<Self>) {
        let Some(frame) = self.overlay.frame.as_mut() else {
            return;
        };
        if !frame.show_transcript || frame.transcript_hidden || frame.leaving {
            return;
        }
        let caption = self.overlay.local_caption.text(
            self.overlay.transcript.text(),
            frame.state.phase == "polishing",
        );
        let text = transcript_tail(caption, rail::tail_limit(frame.transcript_style));
        if frame.transcript != text {
            let frame = Rc::make_mut(frame);
            frame.transcript = text;
            frame.sequence = sequence;
            self.overlay.refresh(self.lang, cx);
        }
    }

    fn seed_caption(&mut self, id: SessionId) -> bool {
        let Some((through, transcript)) = self.desktop.core.dictation_transcript_snapshot(id)
        else {
            return false;
        };
        self.overlay.transcript = transcript;
        self.overlay.transcript_through = through;
        true
    }

    pub(crate) fn sync_live_capsule(&mut self, sequence: u64, cx: &mut Context<Self>) {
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
                self.overlay
                    .show(frame, &self.desktop, &self.prefs, self.lang, cx);
            }
            return;
        }
        let snapshot = self.desktop.core.snapshot();
        self.recover_capsule(
            sequence,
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
        #[cfg(target_os = "linux")]
        if capture.phase == D::Recording {
            // Restoring an already recording session must not replay its cue.
            self.overlay.cue_session = audio;
        }
        if self.overlay.audio != audio {
            self.overlay.audio = audio;
            self.desktop.platform.recording(audio.is_some(), false);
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
            if let Some(id) = active.session_id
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
            self.present_capsule(value, sequence, cx);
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
            Event::DictationStateChanged(state) => {
                let capture = matches!(state.phase, D::Starting | D::Recording);
                if capture {
                    self.overlay.preview = false;
                    #[cfg(target_os = "linux")]
                    if take_start_cue(&mut self.overlay.cue_session, state.session_id, state.phase) {
                        self.desktop.platform.recording(true, self.prefs.audio_cue_on_record);
                    }
                    if state.session_id == self.overlay.audio {
                        if !self.prefs.show_capsule {
                            return;
                        }
                        #[cfg(target_os = "linux")]
                        if let Some(id) = state.session_id
                            && self.overlay.owner == Some(id)
                            && self.prefs.capsule_transcript_enabled
                            && self.overlay.caption_hidden != Some(id)
                            && self.overlay.transcript.text().is_empty()
                            && self.overlay.frame.as_ref().is_some_and(|f| {
                                f.show_transcript
                                    && !f.leaving
                                    && !f.state.selection_polish
                                    && f.state.phase == "recording"
                            })
                            && let Some(text) = self.desktop.platform.poll_offline_caption(id)
                        {
                            self.overlay.local_caption.offline = text;
                            self.refresh_local_caption(event.sequence, cx);
                        }
                        #[cfg(target_os = "linux")]
                        {
                            if self.validate_capsule_windows(cx) {
                                // A dead handle invalidates the fast path even
                                // when the meter level is unchanged (silent
                                // frames): fall through to present_capsule,
                                // which recreates past the throttle.
                                self.overlay.window_retry = None;
                                self.overlay.window_retry_scheduled = None;
                            } else if self.meter_only(state, cx) {
                                return;
                            }
                        }
                        #[cfg(not(target_os = "linux"))]
                        if self.meter_only(state, cx) {
                            return;
                        }
                    }
                    if state.session_id != self.overlay.audio {
                        self.overlay.audio = state.session_id;
                        #[cfg(not(target_os = "linux"))]
                        self.desktop
                            .platform
                            .recording(true, self.prefs.audio_cue_on_record);
                    }
                } else {
                    if self.overlay.audio.is_some()
                        && (self.overlay.audio == state.session_id
                            || self.desktop.core.snapshot().dictation.session_id.is_none())
                    {
                        self.overlay.audio = None;
                        self.desktop.platform.recording(false, false);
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
                        if state.phase == D::Failed
                            && let Some(message) = state.message.as_ref()
                        {
                            let spec = crate::notifications::NotificationSpec::new(
                                self.t("desktop.dictationFailedTitle"),
                                message.clone(),
                                crate::notifications::NotifKind::Error,
                            )
                            .action(crate::notifications::NotifAction::primary(
                                self.t("desktop.viewHistory"),
                                std::rc::Rc::new(|s, _, cx| {
                                    s.go(crate::shell::Page::History, cx)
                                }),
                            ));
                            self.notify(spec, cx);
                        }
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
                    style_menu::project_current_style(
                        &mut frame,
                        &self.desktop.core.snapshot().dictation,
                    );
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
                        self.desktop.platform.recording(false, false);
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
            Event::DictationCompleted(result) if Some(result.session_id) == self.overlay.owner => {
                let mut status = payload(&State::default());
                status.state = Phase::Done;
                status.session_id = Some(result.session_id.to_string());
                use openless_core::types::InsertStatus;
                match result.inserted {
                    InsertStatus::Inserted => {
                        status.inserted_chars = Some(result.polished_text.chars().count() as u32)
                    }
                    InsertStatus::PasteSent => {
                        status.message = Some(self.t(if cfg!(target_os = "linux") {
                            "desktop.linuxInsertionSent"
                        } else {
                            "history.pasteSent"
                        }).to_string())
                    }
                    InsertStatus::CopiedFallback => {
                        status.message = Some(self.t("common.copied").to_string())
                    }
                    InsertStatus::NotRequested => {
                        status.message = Some(self.t("common.saved").to_string())
                    }
                }
                status.elapsed_ms = result.duration_ms;
                self.present_capsule(status, event.sequence, cx);
            }
            #[cfg(target_os = "linux")]
            Event::PolishDelta(delta)
                if event.session_id.is_some()
                    && event.session_id == self.overlay.owner
                    && self.prefs.show_capsule
                    && self.prefs.capsule_transcript_enabled
                    && self.overlay.frame.as_ref().is_some_and(|f| {
                        !f.leaving && !f.state.selection_polish && f.state.phase == "polishing"
                    }) =>
            {
                if self.overlay.local_caption.apply(delta) {
                    self.refresh_local_caption(event.sequence, cx);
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
                if event.session_id == self.overlay.caption_hidden {
                    return;
                }
                if let Some(frame) = self.overlay.frame.as_mut().filter(|f| {
                    !f.leaving
                        && !f.state.selection_polish
                        && matches!(
                            f.state.phase.as_str(),
                            "recording" | "transcribing" | "polishing"
                        )
                }) {
                    let text = transcript_tail(
                        self.overlay.transcript.text(),
                        rail::tail_limit(frame.transcript_style),
                    );
                    if frame.transcript == text {
                        return;
                    }
                    let frame = Rc::make_mut(frame);
                    frame.transcript = text;
                    frame.sequence = event.sequence;
                    self.overlay.refresh(self.lang, cx);
                }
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
                                    pending.message = Some(
                                        s.t("capsule.selectionPolish.polishing").to_string(),
                                    );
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
                                self.t(if cfg!(target_os = "linux") {
                                    "desktop.linuxInsertionSent"
                                } else {
                                    "history.pasteSent"
                                })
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
        let mut state = State::default();
        state.phase = D::Recording;
        state.recording_ready = true;
        state.session_id = Some(SessionId::new());
        self.overlay.preview = true;
        let mut frame = make_frame(payload(&state), 0, &self.prefs);
        frame.interactive = false;
        let caption = self.t("overview.guide.tryDictationTitle");
        let stream = frame.show_transcript && !platform::reduced_motion();
        if !stream {
            frame.transcript = caption.to_string();
        }
        self.overlay.epoch += 1;
        self.overlay.owner = state.session_id;
        self.overlay
            .show(frame, &self.desktop, &self.prefs, self.lang, cx);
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
    start: std::time::Instant,
    aurora: Cell<bool>,
}

impl Preview {
    pub fn new() -> Self {
        Self {
            start: std::time::Instant::now(),
            waveform: Default::default(),
            aurora: Cell::new(false),
        }
    }

    pub fn set_aurora(&self, aurora: bool) {
        self.aurora.set(aurora);
    }
}

impl Render for Preview {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::widgets::{col, dp, row};
        use openless_capsule::Action;
        let reduced = platform::reduced_motion();
        let time = self.start.elapsed().as_secs_f64().min(2.);
        if !reduced && time < 2. && w.is_window_active() {
            w.request_animation_frame();
        }
        let p = crate::widgets::Palette::new(gpui_component::Theme::global(cx).is_dark());
        let mini_aurora = self.aurora.get().then(|| {
            let (_, violet, _, border_alpha) = rail::aurora_colors(p.dark);
            div()
                .relative()
                .w(px(132.))
                .h(px(18.))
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
                .child(rail::aurora_gradient_halves(p.dark, 66.))
        });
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
                    cx.notify();
                }
            }))
            .child(
                col()
                    .items_center()
                    .gap(px(8.))
                    .children(mini_aurora)
                    .child(
                        panel::pill_surface(116., p)
                            .child(
                                panel::control_face(Action::Cancel, p)
                                    .0
                                    .absolute()
                                    .left(px(3.))
                                    .top(px(3.)),
                            )
                            .child(draw::waveform(
                                self.waveform.heights(time, 0.2, true, reduced),
                                panel::wave_ink(p),
                            ))
                            .child(
                                panel::control_face(Action::Confirm, p)
                                    .0
                                    .absolute()
                                    .right(px(3.))
                                    .top(px(3.)),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    #[test]
    fn linux_start_cue_waits_for_recording_once_per_session() {
        let mut last = None;
        let id = Some(super::SessionId::new());
        assert!(!super::take_start_cue(&mut last, id, super::D::Starting));
        assert!(super::take_start_cue(&mut last, id, super::D::Recording));
        assert!(!super::take_start_cue(&mut last, id, super::D::Recording));
        assert!(super::take_start_cue(&mut last, Some(super::SessionId::new()), super::D::Recording));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn local_preview_yields_to_asr_then_polish_without_appending_twice() {
        let mut caption = super::LocalCaption {
            offline: "暂定".into(),
            ..Default::default()
        };
        assert_eq!(caption.text("", false), "暂定");
        assert_eq!(caption.text("识别", false), "识别");
        let delta = |offset, text: &str| openless_core::PolishDelta {
            offset,
            text: text.into(),
            is_final: false,
        };
        assert!(!caption.apply(&delta(4, "lost")));
        assert!(caption.apply(&delta(0, "你好🙂")));
        assert!(caption.apply(&delta(3, "。")));
        assert_eq!(caption.text("识别", true), "你好🙂。");
        assert!(caption.apply(&delta(0, "您好")));
        assert_eq!(caption.text("识别", true), "您好");
        assert_eq!(caption.text("识别", false), "识别");
    }
    use super::{
        capsule_windows_complete, make_frame, payload, terminal_capsule_phase,
        uses_aurora_stage,
    };

    #[test]
    fn inserting_payload_carries_sentinel_for_session() {
        // The 正在确认上屏… (checking insertion) upgrade is decided in present_capsule by polling the
        // host flag for this exact session id; the payload itself must stay
        // bound to the session so another session's sent state cannot leak.
        let mut state = State::default();
        state.phase = D::Inserting;
        let id = SessionId::new();
        state.session_id = Some(id);
        let p = payload(&state);
        assert_eq!(p.message.as_deref(), Some("__capsule_inserting__"));
        assert_eq!(p.session_id.as_deref(), Some(id.to_string().as_str()));
    }

    #[test]
    fn terminal_capsule_phases_recreate_an_empty_window_set() {
        // The incomplete-window throttle must not swallow a terminal frame:
        // it is the last chance to show an empty set for a short session.
        assert!(terminal_capsule_phase("completed"));
        assert!(terminal_capsule_phase("error"));
        assert!(terminal_capsule_phase("cancelled"));
        assert!(!terminal_capsule_phase("recording"));
        assert!(!terminal_capsule_phase("transcribing"));
        assert!(!terminal_capsule_phase("polishing"));
        assert!(!terminal_capsule_phase("idle"));
    }
    use openless_core::{CapsuleTranscriptStyle, DictationStateSnapshot as State, UserPreferences};

    #[test]
    fn capsule_window_completeness_requires_nonempty_match() {
        assert!(capsule_windows_complete(1, 1));
        assert!(capsule_windows_complete(2, 2));
        assert!(!capsule_windows_complete(1, 2));
        assert!(!capsule_windows_complete(0, 1));
        assert!(!capsule_windows_complete(0, 0));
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
}
