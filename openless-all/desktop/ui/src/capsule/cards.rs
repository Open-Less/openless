use super::{Workspace, platform};
use crate::{Desktop, HostMessage, locale::Language, widgets::*};
use gpui::{prelude::*, *};
use openless_core::{
    BackendEvent, BackendEventKind as Event, CapsuleDisplayMode, DictationPhase, PendingCorrection,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const VOCAB_WIDTH: f32 = 320.;
fn vocab_height(rows: usize) -> f32 {
    72. + 36. * rows as f32
}

#[derive(Default)]
pub(super) struct Cards {
    epoch: u64,
    expiry: Option<Task<()>>,
    fallback: Option<String>,
    visible: Option<WindowHandle<Card>>,
    showing_copy: bool,
    locating: bool,
    presented: Vec<String>,
}
impl Cards {
    pub(super) fn fallback_size(&self, cx: &mut App) -> Option<(u64, f32)> {
        self.fallback.as_ref()?;
        self.visible?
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
            let _ = window.update(cx, |_, w, _| w.remove_window());
        }
    }
}
struct Card {
    epoch: u64,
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
    regions: super::regions::Regions,
}
impl Workspace {
    pub(crate) fn feedback_event(&mut self, event: &BackendEvent, cx: &mut Context<Self>) {
        let core = &self.desktop.core;
        match &event.kind {
            Event::InsertFallback(payload) => {
                // Linux keeps last-resort clipboard recovery silent. The backend
                // still reports CopiedFallback so delivery is never overstated.
                if cfg!(target_os = "linux") {
                    return;
                }
                if core
                    .snapshot()
                    .dictation
                    .session_id
                    .is_some_and(|id| Some(id) != event.session_id)
                {
                    return;
                }
                if let Some(text) = payload
                    .copied_text
                    .as_ref()
                    .filter(|v| !v.trim().is_empty())
                {
                    self.overlay.cards.fallback = Some(text.clone());
                    self.show_feedback(cx);
                }
            }
            Event::VocabularySuggestionsChanged(_) => {
                if self.overlay.cards.fallback.is_none() {
                    self.show_feedback(cx)
                }
            }
            Event::DictationStateChanged(state)
                if matches!(
                    state.phase,
                    DictationPhase::Starting | DictationPhase::Recording
                ) =>
            {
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
                if !self.overlay.cards.visible()
                    && (self.overlay.cards.fallback.is_some()
                        || !core.pending_corrections().is_empty())
                {
                    self.show_feedback(cx)
                }
            }
            Event::BackendStopping => self.overlay.cards.close(cx),
            _ => {}
        }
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
        let text = cards
            .fallback
            .as_ref()
            .map(|s| SharedString::from(s.clone()));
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
            && !cards.showing_copy
            && words.len() <= cards.presented.len()
            && let Some(window) = cards.visible
            && window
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
            let policy = self.prefs.vocabulary_learning_settings.suggestion_position;
            let observations = words.iter().map(|w| w.observation_id).collect::<Vec<_>>();
            let host = self.desktop.platform.clone();
            let dimensions = [VOCAB_WIDTH as f64, vocab_height(words.len()) as f64];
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
                    s.present_feedback(None, current, platform::CardPlacement { bounds }, cx);
                });
            })
            .detach();
            return;
        }
        self.present_feedback(text, words, Default::default(), cx);
    }
    fn present_feedback(
        &mut self,
        text: Option<SharedString>,
        words: Vec<PendingCorrection>,
        placement: platform::CardPlacement,
        cx: &mut Context<Self>,
    ) {
        let cards = &mut self.overlay.cards;
        let ttl = words
            .iter()
            .map(|v| v.expires_at_ms)
            .min()
            .map(|time| {
                Duration::from_millis(
                    (time - chrono::Utc::now().timestamp_millis()).clamp(1, 3600000) as u64,
                )
            })
            .unwrap_or(Duration::from_secs(20));
        let Some(display) = platform::targets(CapsuleDisplayMode::CursorScreen, cx)
            .first()
            .cloned()
        else {
            return;
        };
        let screen = platform::work_area(display.as_ref());
        let width = if text.is_some() { 360. } else { VOCAB_WIDTH };
        let width = width.min(f32::from(screen.size.width) - 12.).max(140.);
        let height = if let Some(message) = &text {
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
        };
        let area = size(px(width), px(height).min(screen.size.height));
        let (x_gap, y_gap) = if cfg!(target_os = "macos") {
            (12., 12.)
        } else {
            (18., 40.)
        };
        let start = point(
            (screen.right() - area.width - px(x_gap)).max(screen.left()),
            (screen.bottom() - area.height - px(y_gap)).max(screen.top()),
        );
        cards.showing_copy = text.is_some();
        let epoch = cards.epoch;
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(start, area))),
            app_id: Some(crate::WINDOW_APP_ID.into()),
            display_id: Some(display.id()),
            titlebar: None,
            kind: WindowKind::PopUp,
            #[cfg(target_os = "linux")]
            window_decorations: Some(WindowDecorations::Client),
            focus: false,
            show: !cfg!(windows),
            is_movable: false,
            is_minimizable: false,
            is_resizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        let desktop = self.desktop.clone();
        let lang = self.lang;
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
        match cx.open_window(options, move |w, cx| {
            platform::prepare(w, display.id(), area, Some(placement), cx);
            cx.new(|_| Card {
                epoch,
                text,
                words,
                desktop,
                p,
                lang,
                created: Instant::now(),
                copied: false,
                copying: false,
                copy_timer: None,
                failed: false,
                busy: None,
                reduced: platform::reduced_motion(),
                regions: Default::default(),
            })
        }) {
            Ok(window) => {
                cards.visible = Some(window);
                self.expire_feedback(ttl, cx);
            }
            Err(e) => log::warn!("Feedback window: {e}"),
        }
    }
}

impl Card {
    fn resolve(&mut self, id: String, accept: bool, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(id.clone());
        self.failed = false;
        let core = self.desktop.core.clone();
        let send = self.desktop.messages.clone();
        let epoch = self.epoch;
        let job = tokio::task::spawn_blocking(move || {
            if accept {
                match core.accept_pending_correction(&id) {
                    Err(error) if error.message == "learningSourceExpired" => {
                        Ok(core.reject_pending_correction(&id))
                    }
                    result => result.map(|v| v.is_some()),
                }
            } else {
                Ok(core.reject_pending_correction(&id))
            }
        });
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
        #[cfg(target_os = "linux")]
        let task = self.desktop.copy_clicked(text.to_string());
        #[cfg(not(target_os = "linux"))]
        let task = {
            let platform = self.desktop.platform.clone();
            let write = tokio::task::spawn_blocking(move || platform.copy_fallback(&text));
            async move { Some(matches!(write.await, Ok(Ok(())))) }
        };
        self.copy_timer = Some(cx.spawn(async move |view, cx| {
            let result = task.await;
            let ok = result == Some(true);
            let _ = view.update(cx, |s, cx| {
                s.copying = false;
                s.copied = ok;
                s.failed = result == Some(false);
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
                col()
                    .id("fallback")
                    .max_h(dp(144.))
                    .overflow_y_scroll()
                    .child(
                        paragraph(text, 13., p.ink)
                            .line_height(dp(18.))
                            .flex_shrink_0(),
                    ),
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
                        col()
                            .id("vocabulary")
                            .hover_group("vocab-float")
                            .overflow_y_scroll()
                            .gap(dp(8.))
                            .children(self.words.iter().map(|w| self.suggestion(w, cx))),
                    ),
                ),
            })
    }
}
impl Render for Card {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
