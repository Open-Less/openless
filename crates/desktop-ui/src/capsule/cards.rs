use super::Workspace;
use crate::ui::ToastTone;
use crate::{
    Desktop, HostMessage,
    locale::Language,
    widgets::*,
    window_manager::{self, ManagedOverlay, OverlayAnchor, logical_size_ceil},
};
use gpui::{prelude::*, *};
use openless_core::{
    BackendEvent, BackendEventKind as Event, CapsuleDisplayMode, DictationPhase, PendingCorrection,
    SessionId,
    events::feedback::{Fallback, RecoveryText, reconcile_unsaved_recovery_plan},
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

const VOCAB_WIDTH: f32 = 320.;
const UNSAVED_KEY_PREFIX: &str = "dictation-";
/// Vocabulary suggestions remain above a fading recording indicator.
const VOCAB_BOTTOM_LIFT: f32 = 76.;

fn card_bottom_pad(copy: bool, explicit: bool, scale: f32) -> f32 {
    if copy {
        window_manager::CapsuleMetrics::for_scale(scale).stage_bottom_pad
    } else if explicit {
        12. * scale
    } else {
        (12. + VOCAB_BOTTOM_LIFT) * scale
    }
}
const COPIED_CONFIRMATION_MS: u64 = 2400;

/// A terminal dictation state (Completed/Failed/Cancelled/Idle) must surface a
/// pending fallback or vocabulary card once the capsule audio/frame settles.
fn should_present_feedback_card(
    card_visible: bool,
    fallback_pending: bool,
    vocabulary_pending: bool,
    audio_active: bool,
    preview: bool,
) -> bool {
    !card_visible && !audio_active && !preview && (fallback_pending || vocabulary_pending)
}

pub(crate) fn unsaved_dictation_key(id: SessionId) -> String {
    format!("{UNSAVED_KEY_PREFIX}{id}")
}

pub(crate) fn unsaved_session_id(key: &str) -> Option<SessionId> {
    let raw = key.strip_prefix(UNSAVED_KEY_PREFIX)?;
    uuid::Uuid::parse_str(raw).ok().map(SessionId::from_uuid)
}

pub(crate) fn unsaved_dictation_notification_spec(
    lang: Language,
    id: SessionId,
) -> crate::notifications::NotificationSpec {
    use crate::notifications::{NotifAction, NotifKind, NotificationSpec};
    let copy = |original: bool, action_idx: usize| {
        std::rc::Rc::new(
            move |workspace: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| {
                workspace.copy_unsaved_dictation(id, original, action_idx, cx);
            },
        )
    };
    NotificationSpec::new(
        lang.t("desktop.archiveWarning"),
        lang.t("desktop.temporaryCopy"),
        NotifKind::Error,
    )
    .key(unsaved_dictation_key(id))
    .keep_on_action()
    .action(NotifAction::primary(
        lang.t("desktop.copyOutput"),
        copy(false, 0),
    ))
    .action(NotifAction::secondary(
        lang.t("desktop.copyOriginal"),
        copy(true, 1),
    ))
}

fn vocab_height(rows: usize) -> f32 {
    72. + 36. * rows as f32
}

struct CopiedText {
    session: Option<SessionId>,
    display: Option<DisplayId>,
    text: SharedString,
}

#[derive(Default)]
pub(super) struct Cards {
    epoch: u64,
    expiry: Option<Task<()>>,
    recovery_timers: HashMap<SessionId, Task<()>>,
    presented_recoveries: HashSet<SessionId>,
    fallback: Option<CopiedText>,
    visible: Option<ManagedOverlay<Card>>,
    locating: bool,
    presented: Vec<String>,
}
impl Cards {
    pub(super) fn replaces_capsule(&self, session: Option<SessionId>) -> bool {
        self.visible.is_some()
            && session.is_some()
            && self
                .fallback
                .as_ref()
                .is_some_and(|copy| copy.session == session)
    }

    pub(super) fn fallback_size(&self, cx: &mut App) -> Option<(u64, f32)> {
        self.fallback.as_ref()?;
        self.visible
            .as_ref()?
            .handle
            .update(cx, |_, w, _| {
                (self.epoch, f32::from(w.viewport_size().height))
            })
            .ok()
    }

    pub(super) fn visible(&self) -> bool {
        self.visible.is_some() || self.locating
    }
    fn close(&mut self, cx: &mut App) {
        self.epoch += 1;
        self.expiry = None;
        self.locating = false;
        self.presented.clear();
        if let Some(window) = self.visible.take() {
            window.close(cx);
        }
    }
}
struct Card {
    epoch: u64,
    scale: f32,
    text: Option<SharedString>,
    words: Vec<PendingCorrection>,
    desktop: Arc<Desktop>,
    p: Palette,
    lang: Language,
    created: Instant,
    copied: bool,
    copying: bool,
    copy_timer: Option<Task<()>>,
    failed: bool,
    busy: Option<String>,
    reduced: bool,
    bottom_pad: f32,
    regions: super::regions::Regions,
}
impl Workspace {
    pub(crate) fn feedback_event(&mut self, event: &BackendEvent, cx: &mut Context<Self>) {
        let core = &self.desktop.core;
        match &event.kind {
            Event::InsertFallback(payload) => {
                match payload.recovery(event.session_id, || core.snapshot().dictation.session_id) {
                    Fallback::Ignore => {}
                    Fallback::ReconcileUnsaved => self.sync_unsaved_dictations(cx),
                    Fallback::OfferCopy(text) => {
                        let display = if self.overlay.owner == event.session_id
                            && self.overlay.display_mode != Some(CapsuleDisplayMode::AllScreens)
                        {
                            self.overlay.screens.first().map(|(id, _)| *id)
                        } else {
                            None
                        };
                        self.overlay.cards.fallback = Some(CopiedText {
                            session: event.session_id,
                            display,
                            text: SharedString::from(text.to_owned()),
                        });
                        self.show_feedback(cx);
                    }
                }
            }
            Event::VocabularySuggestionsChanged(_) => {
                if self.overlay.cards.fallback.is_none() {
                    self.show_feedback(cx)
                }
            }
            Event::DictationStateChanged(state) if state.is_capturing() => {
                self.reset_feedback(cx);
            }
            Event::DictationStateChanged(state)
                if matches!(
                    state.phase,
                    DictationPhase::Idle
                        | DictationPhase::Completed
                        | DictationPhase::Failed
                        | DictationPhase::Cancelled
                ) =>
            {
                if should_present_feedback_card(
                    self.overlay.cards.visible(),
                    self.overlay.cards.fallback.is_some(),
                    !core.pending_corrections().is_empty(),
                    self.overlay.audio.is_some(),
                    self.overlay.preview,
                ) {
                    self.show_feedback(cx)
                }
            }
            Event::BackendStopping => {
                self.overlay.cards.close(cx);
                self.overlay.cards.recovery_timers.clear();
                self.prune_unsaved_dictations(cx);
            }
            _ => {}
        }
    }

    fn schedule_unsaved_expiry(
        &mut self,
        id: SessionId,
        remaining: Duration,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.cards.recovery_timers.contains_key(&id) {
            return;
        }
        // A replayed notification or refresh must not restart the original expiry period.
        let task = cx.spawn(async move |view, cx| {
            Timer::after(remaining.saturating_add(Duration::from_millis(50))).await;
            let _ = view.update(cx, |s, cx| {
                s.overlay.cards.recovery_timers.remove(&id);
                s.prune_unsaved_dictations(cx);
            });
        });
        self.overlay.cards.recovery_timers.insert(id, task);
    }

    pub(crate) fn has_presented_unsaved_dictation(&self, id: SessionId) -> bool {
        self.overlay.cards.presented_recoveries.contains(&id)
    }

    pub(crate) fn sync_unsaved_dictations(&mut self, cx: &mut Context<Self>) {
        let live = self.desktop.core.unsaved_dictation_sessions();
        self.apply_unsaved_dictations(&live, true, cx);
    }

    pub(crate) fn prune_unsaved_dictations(&mut self, cx: &mut Context<Self>) {
        let live = self.desktop.core.unsaved_dictation_sessions();
        self.apply_unsaved_dictations(&live, false, cx);
    }

    pub(crate) fn apply_unsaved_dictations(
        &mut self,
        live: &[(SessionId, Duration)],
        rebuild: bool,
        cx: &mut Context<Self>,
    ) {
        let (removed, kept_ids, count) = self.notifications_view.update(cx, |overlay, cx| {
            let mut kept = Vec::new();
            let removed = overlay.prune_retained(
                |key| match unsaved_session_id(key) {
                    Some(id) if live.iter().any(|(live_id, _)| *live_id == id) => {
                        kept.push(id);
                        true
                    }
                    Some(_) => false,
                    None => true,
                },
                cx,
            );
            (removed, kept, overlay.unread_count())
        });
        self.overlay
            .cards
            .recovery_timers
            .retain(|id, _| live.iter().any(|(live_id, _)| live_id == id));
        let plan = {
            let active_timers = &self.overlay.cards.recovery_timers;
            reconcile_unsaved_recovery_plan(
                live,
                &mut self.overlay.cards.presented_recoveries,
                &kept_ids,
                |id| active_timers.contains_key(&id),
                rebuild,
            )
        };
        if removed && self.unread_notifications != count {
            self.unread_notifications = count;
            cx.notify();
        }
        for (id, _) in plan.to_present {
            self.notify(unsaved_dictation_notification_spec(self.lang, id), cx);
        }
        for (id, remaining) in plan.to_schedule {
            self.schedule_unsaved_expiry(id, remaining, cx);
        }
    }

    pub(crate) fn copy_unsaved_dictation(
        &mut self,
        id: SessionId,
        original: bool,
        action_idx: usize,
        cx: &mut Context<Self>,
    ) {
        let notif_key = unsaved_dictation_key(id);
        let text = match self.desktop.core.read_unsaved_result(id, original) {
            RecoveryText::Available(text) => text,
            missing => {
                let shown = if matches!(missing, RecoveryText::Expired) {
                    self.prune_unsaved_dictations(cx);
                    false
                } else {
                    self.finish_unsaved_copy_feedback(&notif_key, action_idx, false, cx)
                };
                if !shown {
                    self.toast_status(
                        self.t("insertFallbackCard.copyFailed"),
                        ToastTone::Error,
                        cx,
                    );
                }
                return;
            }
        };
        let copy_key = format!("{notif_key}:{action_idx}");
        self.copy_for_key_result(copy_key, text, cx, move |ws, ok, _seq, cx| {
            if !ws.finish_unsaved_copy_feedback(&notif_key, action_idx, ok, cx) {
                let (key, tone) = if ok {
                    ("common.copied", ToastTone::Done)
                } else {
                    ("insertFallbackCard.copyFailed", ToastTone::Error)
                };
                ws.toast_status(ws.t(key), tone, cx);
            }
        });
    }

    pub(crate) fn finish_unsaved_copy_feedback(
        &mut self,
        notif_key: &str,
        action_idx: usize,
        ok: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let (seq, count) = self.notifications_view.update(cx, |overlay, cx| {
            let seq = overlay.set_action_copy_result(notif_key, action_idx, ok, cx);
            (seq, overlay.unread_count())
        });
        if self.unread_notifications != count {
            self.unread_notifications = count;
            cx.notify();
        }
        if ok && let Some(seq) = seq {
            let notif_key = notif_key.to_owned();
            cx.spawn(async move |view, cx| {
                Timer::after(Duration::from_millis(1500)).await;
                let _ = view.update(cx, |s, cx| {
                    s.notifications_view.update(cx, |overlay, cx| {
                        overlay.clear_action_copy_feedback(&notif_key, action_idx, seq, cx);
                    });
                });
            })
            .detach();
        }
        seq.is_some()
    }
    fn expire_feedback(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let epoch = self.overlay.cards.epoch;
        self.overlay.cards.expiry = Some(cx.spawn(async move |view, cx| {
            Timer::after(delay).await;
            let _ = view.update(cx, |s, cx| s.dismiss_feedback(epoch, cx));
        }));
    }
    pub fn hover_feedback(&mut self, epoch: u64, hover: bool, cx: &mut Context<Self>) {
        if self.overlay.cards.epoch != epoch {
            return;
        }
        if hover {
            self.overlay.cards.expiry = None
        } else {
            self.expire_feedback(Duration::from_secs(20), cx)
        }
    }
    pub fn dismiss_feedback(&mut self, epoch: u64, cx: &mut Context<Self>) {
        if self.overlay.cards.epoch != epoch {
            return;
        }
        self.overlay.cards.fallback = None;
        self.overlay.cards.presented.clear();
        self.show_feedback(cx)
    }
    pub(super) fn reset_feedback(&mut self, cx: &mut Context<Self>) {
        if self.overlay.cards.visible() {
            self.overlay.cards.close(cx);
        }
        self.overlay.cards.fallback = None;
    }
    pub(super) fn show_feedback(&mut self, cx: &mut Context<Self>) {
        let cards = &mut self.overlay.cards;
        if self.overlay.audio.is_some() || self.overlay.preview {
            cards.close(cx);
            return;
        }
        let text = cards.fallback.as_ref().map(|copy| copy.text.clone());
        let words = if text.is_none() {
            self.desktop.core.pending_corrections()
        } else {
            vec![]
        };
        if text.is_none()
            && !words.is_empty()
            && cards.visible()
            && cards.presented.iter().eq(words.iter().map(|word| &word.id))
        {
            return;
        }
        if text.is_none()
            && !words.is_empty()
            && words.len() <= cards.presented.len()
            && let Some(window) = cards.visible.as_ref()
            && window
                .handle
                .update(cx, |card, _, cx| {
                    card.words = words.clone();
                    card.busy = None;
                    card.failed = false;
                    cx.notify();
                })
                .is_ok()
        {
            cards.presented = words.iter().map(|word| word.id.clone()).collect();
            return;
        }
        cards.close(cx);
        if text.is_none() && words.is_empty() {
            return;
        }
        cards
            .presented
            .extend(words.iter().map(|word| word.id.clone()));
        #[cfg(windows)]
        if !words.is_empty() {
            let scale = window_manager::system_text_scale();
            let policy = self.prefs.vocabulary_learning_settings.suggestion_position;
            let observations = words.iter().map(|w| w.observation_id).collect::<Vec<_>>();
            let host = self.desktop.platform.clone();
            let dimensions = [
                (VOCAB_WIDTH * scale).ceil() as f64,
                (vocab_height(words.len()) * scale).ceil() as f64,
            ];
            let epoch = cards.epoch;
            cards.locating = true;
            let task = tokio::spawn(async move {
                let lookup = tokio::task::spawn_blocking(move || {
                    host.vocabulary_bounds(&observations, policy, dimensions)
                });
                tokio::time::timeout(Duration::from_millis(180), lookup)
                    .await
                    .ok()?
                    .ok()?
            });
            cx.spawn(async move |view, cx| {
                let bounds = task.await.ok().flatten();
                let _ = view.update(cx, |s, cx| {
                    if s.overlay.cards.epoch != epoch {
                        return;
                    }
                    s.overlay.cards.locating = false;
                    if s.overlay.audio.is_some() || s.overlay.preview {
                        return;
                    }
                    let current = s.desktop.core.pending_corrections();
                    if !current
                        .iter()
                        .map(|v| &v.id)
                        .eq(words.iter().map(|v| &v.id))
                    {
                        s.show_feedback(cx);
                        return;
                    }
                    let explicit = bounds.map(|r| window_manager::PhysicalRect {
                        left: r.left,
                        top: r.top,
                        right: r.right,
                        bottom: r.bottom,
                    });
                    s.present_feedback(None, current, explicit, cx);
                });
            })
            .detach();
            return;
        }
        self.present_feedback(text, words, None, cx);
    }
    fn present_feedback(
        &mut self,
        text: Option<SharedString>,
        words: Vec<PendingCorrection>,
        explicit_bounds: Option<window_manager::PhysicalRect>,
        cx: &mut Context<Self>,
    ) {
        let scale = window_manager::system_text_scale();
        let cards = &mut self.overlay.cards;
        let ttl = words
            .iter()
            .map(|v| v.expires_at_ms)
            .min()
            .map(|time| {
                Duration::from_millis(
                    time.saturating_sub(jiff::Timestamp::now().as_millisecond())
                        .clamp(1, 3600000) as u64,
                )
            })
            .unwrap_or(Duration::from_secs(20));
        // A pointer or foreground-window move during processing must not
        // relocate the copy acknowledgement to another display.
        let display = match cards.fallback.as_ref().and_then(|copy| copy.display) {
            Some(id) => cx
                .displays()
                .into_iter()
                .find(|screen| screen.id() == id)
                .or_else(|| cx.primary_display()),
            None => match crate::capsule::display_mode(&self.prefs) {
                CapsuleDisplayMode::AllScreens => cx.primary_display(),
                mode => window_manager::targets(mode, cx).into_iter().next(),
            },
        };
        let Some(display) = display else {
            return;
        };
        let screen = window_manager::work_area(display.as_ref());
        let base_width = if text.is_some() { 360. } else { VOCAB_WIDTH } * scale;
        let width = base_width.min(f32::from(screen.size.width) - 12.).max(140.);
        let base_height = if let Some(message) = &text {
            let units = message.chars().take(480).fold((0, 0), |(line, x), c| {
                let step = if c.is_ascii() { 1 } else { 2 };
                if c == '\n' {
                    (line + 1, 0)
                } else if x + step > 43 {
                    (line + 1, step)
                } else {
                    (line, x + step)
                }
            });
            (112. + 18. * (units.0 + 1).min(8) as f32).min(285.)
        } else {
            vocab_height(words.len())
        } * scale;
        let bottom_pad = card_bottom_pad(text.is_some(), explicit_bounds.is_some(), scale);
        let extra = bottom_pad - 12. * scale;
        let available_height = (f32::from(screen.size.height) - extra).max(120. * scale);
        let area = logical_size_ceil(width, base_height.min(available_height) + extra);
        let anchor = explicit_bounds
            .map(OverlayAnchor::ExplicitPhysical)
            .unwrap_or(OverlayAnchor::BottomCenter);
        let epoch = cards.epoch;
        let desktop = self.desktop.clone();
        let lang = self.lang;
        let initially_copied = text.is_some();
        let mut p = self.p;
        if p.dark {
            p.bg = rgb(0x1b222c).into();
            p.ink = rgb(0xf4f7fb).into();
            p.surface = rgb(0x26313f).into();
            p.line = rgba(0xe2e8f01f).into();
        } else {
            p.bg = rgb(0xfafafa).into();
            p.ink = rgb(0x2a2a2d).into();
            p.line = black().opacity(0.10);
        }
        match window_manager::open_popup_overlay(
            display.id(),
            screen,
            area,
            anchor,
            cx,
            move |_, cx| {
                cx.new(|cx| {
                    let mut card = Card {
                        epoch,
                        scale,
                        text,
                        words,
                        desktop,
                        p,
                        lang,
                        created: Instant::now(),
                        copied: initially_copied,
                        copying: false,
                        copy_timer: None,
                        failed: false,
                        busy: None,
                        reduced: window_manager::reduced_motion(),
                        bottom_pad,
                        regions: Default::default(),
                    };
                    // Core already placed the final text on the clipboard before
                    // emitting CopiedFallback, so show immediate copied feedback
                    // and then let the button return to "Copy".
                    if initially_copied {
                        card.arm_copied_timer(Duration::from_millis(COPIED_CONFIRMATION_MS), cx);
                    }
                    card
                })
            },
        ) {
            Ok(window) => {
                cards.visible = Some(window);
                if cards.replaces_capsule(self.overlay.owner) {
                    self.overlay.epoch += 1;
                    self.overlay.close(cx);
                }
                self.expire_feedback(ttl, cx);
            }
            Err(e) => log::warn!("Feedback window: {e}"),
        }
    }
}

impl Card {
    fn arm_copied_timer(&mut self, duration: Duration, cx: &mut Context<Self>) {
        self.copied = true;
        self.copy_timer = Some(cx.spawn(async move |view, cx| {
            Timer::after(duration).await;
            let _ = view.update(cx, |s, cx| {
                if !s.copying {
                    s.copied = false;
                    cx.notify();
                }
            });
        }));
    }

    fn resolve(&mut self, id: String, accept: bool, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(id.clone());
        self.failed = false;
        let core = self.desktop.core.clone();
        let send = self.desktop.messages.clone();
        let epoch = self.epoch;
        let job = tokio::task::spawn_blocking(move || core.resolve_pending_correction(&id, accept));
        cx.spawn(async move |view, cx| match job.await {
            Ok(Ok(true)) => {}
            Ok(Ok(false)) => {
                let _ = send.try_send(HostMessage::DismissFeedback(epoch));
            }
            _ => {
                let _ = view.update(cx, |s, cx| {
                    s.failed = true;
                    s.busy = None;
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify()
    }
    fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.text.clone() else {
            return;
        };
        if self.copying {
            return;
        }
        self.copy_timer = None;
        self.copying = true;
        self.failed = false;
        let platform = self.desktop.platform.clone();
        let task = tokio::task::spawn_blocking(move || platform.copy_fallback(&text));
        self.copy_timer = Some(cx.spawn(async move |view, cx| {
            let ok = matches!(task.await, Ok(Ok(())));
            let _ = view.update(cx, |s, cx| {
                s.copying = false;
                s.copied = ok;
                s.failed = !ok;
                cx.notify();
            });
            if ok {
                Timer::after(Duration::from_millis(1600)).await;
                let _ = view.update(cx, |s, cx| {
                    s.copied = false;
                    cx.notify();
                });
            }
        }));
        cx.notify();
    }

    fn fallback(&self, text: SharedString, cx: &Context<Self>) -> Div {
        let p = self.p;
        let title = self.lang.t(if self.failed {
            "insertFallbackCard.copyFailed"
        } else if self.copied {
            "insertFallbackCard.copied"
        } else {
            "insertFallbackCard.copy"
        });
        let button = p
            .primary("copy", title)
            .h(dp(28.))
            .flex_1()
            .min_w_0()
            .when_else(
                self.copying,
                |d| d.opacity(0.6),
                |d| d.on_click(cx.listener(|s, _, _, cx| s.copy(cx))),
            );
        let dismiss = p
            .button("dismiss", self.lang.t("insertFallbackCard.dismiss"))
            .h(dp(28.))
            .on_click(cx.listener(|s, _, _, _| {
                let _ = s
                    .desktop
                    .messages
                    .try_send(HostMessage::DismissFeedback(s.epoch));
            }));
        col()
            .gap(dp(10.))
            .child(
                crate::ui::OverlayScroll::new(
                    "fallback",
                    p,
                    col().child(
                        paragraph(text, 13., p.ink)
                            .line_height(dp(18.))
                            .flex_shrink_0(),
                    ),
                )
                .fit_content()
                .max_h(dp(144.)),
            )
            .child(
                row()
                    .gap(dp(8.))
                    .w_full()
                    .flex_shrink_0()
                    .child(button)
                    .child(dismiss),
            )
    }

    fn suggestion(&self, word: &PendingCorrection, cx: &Context<Self>) -> Div {
        let p = self.p;
        let action = |accept| {
            let (name, glyph, title) = if accept {
                ("accept", "check", "vocabCard.accept")
            } else {
                ("reject", "close", "vocabCard.reject")
            };
            let id = word.id.clone();
            let key =
                ElementId::NamedChild(Box::new(SharedString::from(id.clone()).into()), name.into());
            let button = if accept {
                p.solid(key, p.ink)
            } else {
                p.control(key).bg(p.surface)
            };
            let ink = if accept { p.bg } else { p.ink };
            let hint = self.lang.t(title);
            button
                .size(dp(28.))
                .child(icon(glyph, 13., ink))
                .hover_label_in("vocab-float", Placement::Top, hint)
                .when_else(
                    self.busy.is_some(),
                    |d| d.opacity(0.55).cursor_default(),
                    |d| {
                        d.on_click(
                            cx.listener(move |s, _, _, cx| s.resolve(id.clone(), accept, cx)),
                        )
                    },
                )
        };
        let full = SharedString::from(format!("{} → {}", word.pattern, word.replacement));
        let change = row()
            .id(SharedString::from(word.id.clone()))
            .flex_1()
            .gap(dp(5.))
            .overflow_hidden()
            .font_family(if cfg!(target_os = "macos") {
                "Menlo"
            } else if cfg!(windows) {
                "Consolas"
            } else {
                "monospace"
            })
            .child(
                label(word.pattern.clone(), 12.5, p.ink.opacity(0.46))
                    .max_w(relative(0.43))
                    .truncate(),
            )
            .child(label("→", 12., p.ink.opacity(0.4)).flex_shrink_0())
            .child(
                label(word.replacement.clone(), 12.5, p.ink)
                    .min_w_0()
                    .truncate(),
            )
            .hover_label_in("vocab-float", Placement::Top, full);
        row()
            .h(dp(28.))
            .flex_shrink_0()
            .gap(dp(8.))
            .child(change)
            .child(action(true))
            .child(action(false))
    }

    fn content(&self, cx: &Context<Self>) -> Div {
        if let Some(text) = &self.text {
            return self.fallback(text.clone(), cx);
        }
        let observed = self.words.iter().any(|v| v.observation_id.is_some());
        let title = self.lang.t(if self.failed {
            "desktop.saveFailed"
        } else if observed {
            "historyLearning.observed"
        } else {
            "vocabCard.title"
        });
        col()
            .gap(dp(10.))
            .child(
                label(
                    title,
                    11.,
                    if self.failed {
                        self.p.red
                    } else {
                        self.p.ink.opacity(0.58)
                    },
                )
                .line_height(dp(16.))
                .truncate()
                .flex_shrink_0(),
            )
            .child(crate::motion::Disclosure {
                id: "vocab-card-rows".into(),
                body: Some(
                    div().w_full().child(
                        crate::ui::OverlayScroll::new(
                            "vocabulary",
                            self.p,
                            col()
                                .hover_group("vocab-float")
                                .gap(dp(8.))
                                .children(self.words.iter().map(|w| self.suggestion(w, cx))),
                        )
                        .fit_content(),
                    ),
                ),
            })
    }
}
impl Render for Card {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        w.set_rem_size(px(16. * self.scale));
        self.reduced = window_manager::reduced_motion();
        let cfg = crate::motion::config();
        let elapsed_ms = self.created.elapsed().as_secs_f32() * 1000.;
        let (scale, dy, alpha) = if crate::capsule::transitions_disabled() {
            (1., px(0.), 1.)
        } else if self.reduced {
            let dur = cfg.scale_ms(crate::motion::REDUCED);
            let t = (elapsed_ms / dur).clamp(0., 1.);
            if t < 1. {
                w.request_animation_frame();
            }
            (1., px(0.), crate::motion::EASE_OUT.at(t))
        } else {
            let total_ms = cfg.scale_ms(crate::motion::TOAST_DURATION_MS);
            if elapsed_ms < total_ms {
                w.request_animation_frame();
            }
            let unscaled = elapsed_ms * cfg.effective_speed();
            let progress = crate::motion::EASE_OUT
                .at((unscaled / crate::motion::TOAST_DURATION_MS).clamp(0., 1.));
            let hidden = 1. - progress;
            let opacity = crate::motion::EASE_OUT
                .at((unscaled / crate::motion::TOAST_OPACITY_MS).clamp(0., 1.));
            let scale = 1. - (1. - crate::motion::TOAST_START_SCALE) * hidden;
            let dy = dp(cfg.toast_offset * hidden).to_pixels(w.rem_size());
            (scale, dy, opacity)
        };
        let p = self.p;
        let tx = self.desktop.messages.clone();
        let epoch = self.epoch;
        let card = col()
            .id("card")
            .max_h(relative(1.))
            .flex_shrink_0()
            .rounded(dp(22.))
            .p(dp(12.))
            .bg(p.bg)
            .shadow(vec![super::panel::shadow(p.dark)])
            .border_1()
            .border_color(p.line)
            .on_hover(move |hover, _, _| {
                let _ = tx.try_send(HostMessage::HoverFeedback(epoch, *hover));
            })
            .child(self.content(cx))
            .map(|d| self.regions.mark(d));
        let hover_layer = crate::hover::layer(p, w, cx);
        let root = col()
            .map(|d| self.regions.apply(d))
            .size_full()
            .p(dp(12.))
            .pb(px(self.bottom_pad))
            .justify_end()
            .child(crate::motion::project(
                card,
                scale,
                point(px(0.), dy),
                alpha,
                true,
            ))
            .children(hover_layer);
        crate::hover::attach_root(root)
    }
}

#[cfg(test)]
mod tests {
    use super::{should_present_feedback_card, unsaved_dictation_key, unsaved_session_id};
    use openless_core::SessionId;

    #[test]
    fn unsaved_session_id_parses_only_dictation_uuid_keys() {
        let id = SessionId::new();
        let key = unsaved_dictation_key(id);
        assert_eq!(unsaved_session_id(&key), Some(id));
        assert_eq!(unsaved_session_id("dictation-not-a-uuid"), None);
        assert_eq!(unsaved_session_id(&format!("other-{id}")), None);
        assert_eq!(unsaved_session_id("app-update"), None);
    }

    #[test]
    fn copy_replaces_the_pill_at_its_actual_bottom_edge_without_moving_vocabulary() {
        use crate::window_manager::CapsuleMetrics;
        for scale in [0.75, 0.9, 1., 1.1, 1.25, 1.5] {
            assert_eq!(
                super::card_bottom_pad(true, false, scale),
                CapsuleMetrics::for_scale(scale).stage_bottom_pad
            );
            assert_eq!(super::card_bottom_pad(false, true, scale), 12. * scale);
            assert_eq!(super::card_bottom_pad(false, false, scale), 88. * scale);
        }
    }

    #[test]
    fn fallback_card_survives_copied_fallback_completion_event_sequence() {
        // InsertFallback arrives while capsule audio may still be active. The
        // pending fallback must wait, then surface once the terminal state
        // clears audio.
        assert!(!should_present_feedback_card(
            false, true, false, true, false
        ));
        // DictationStateChanged(Completed) clears audio and shows the card.
        assert!(should_present_feedback_card(
            false, true, false, false, false
        ));
        // A later Completed/DictationCompleted event must not reset/reopen the
        // already visible card.
        assert!(!should_present_feedback_card(
            true, true, false, false, false
        ));
        // Preview/audio still suppress reopening.
        assert!(!should_present_feedback_card(
            false, true, false, false, true
        ));
        // With no pending fallback or vocabulary card, nothing opens.
        assert!(!should_present_feedback_card(
            false, false, false, false, false
        ));
        // Existing vocabulary behavior is preserved.
        assert!(should_present_feedback_card(
            false, false, true, false, false
        ));
    }
}
