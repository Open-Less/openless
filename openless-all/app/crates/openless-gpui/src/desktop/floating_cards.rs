//! Floating non-activating overlay cards matching official React `Capsule.tsx`:
//! - `InsertFallbackCard` (bottom-right, when text insertion falls back)
//! - `VocabSuggestionCard` (bottom-right, when pending vocabulary learning suggestions arrive)
//! - `SelectionPolishNotice` (bottom-center pill, during/after selection polish)

use super::Desktop;
use crate::{locale::Catalog, native};
use gpui::{
    Animation, AnimationExt, Bounds, ClipboardItem, Context, ElementId, FontWeight, IntoElement,
    Render, SharedString, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle,
    WindowKind, WindowOptions, div, point, prelude::*, px, rgba, size,
};
use openless_core::{
    OpenLessBackend, SelectionPhase, SelectionSnapshot, shared_types::PendingCorrection,
};
use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const FALLBACK_TTL: Duration = Duration::from_secs(20);
const COPIED_FEEDBACK: Duration = Duration::from_millis(1600);
const SELECTION_SETTLE_TTL: Duration = Duration::from_millis(1650);

fn card_colors(dark: bool) -> (u32, u32, u32, u32, u32, u32) {
    if dark {
        // (bg, border, ink, muted, btn_sec_bg, btn_pri_bg)
        (0x1b222cf5, 0xe2e8f024, 0xf4f7fbff, 0x94a3b8ff, 0x26313fff, 0x3979f3ff)
    } else {
        (0xfafafaf5, 0x0000001a, 0x18181bff, 0x64748bff, 0x0000000f, 0x2563ebff)
    }
}

fn target_display_and_work_area(
    window: &Window,
    cx: &gpui::App,
) -> Option<(gpui::DisplayId, (f32, f32, f32, f32))> {
    let displays = cx.displays();
    let target_id = native::panel_display(false);
    let display = displays
        .iter()
        .find(|d| u32::from(d.id()) == target_id)
        .cloned()
        .or_else(|| window.display(cx))
        .or_else(|| cx.primary_display())?;
    let id = display.id();
    let area = display.bounds();
    let work = native::panel_work_area(id).unwrap_or((
        #[cfg(target_os = "macos")]
        0.0,
        #[cfg(not(target_os = "macos"))]
        f32::from(area.origin.x),
        #[cfg(target_os = "macos")]
        0.0,
        #[cfg(not(target_os = "macos"))]
        f32::from(area.origin.y),
        f32::from(area.size.width),
        f32::from(area.size.height),
    ));
    Some((id, work))
}

fn open_floating_panel<V: Render + 'static>(
    display_id: gpui::DisplayId,
    bounds: Bounds<gpui::Pixels>,
    interactive: bool,
    cx: &mut Context<Desktop>,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> Option<WindowHandle<V>> {
    let options = WindowOptions {
        display_id: Some(display_id),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: false,
        show: false,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        kind: WindowKind::PopUp,
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some(env!("OPENLESS_APP_ID").into()),
        ..Default::default()
    };
    cx.open_window(options, move |window, cx| {
        native::show_panel_at(window, display_id, bounds);
        native::panel_input(window, interactive);
        window.on_next_frame(move |window, _| {
            native::show_panel_at(window, display_id, bounds);
            native::panel_input(window, interactive);
        });
        cx.new(|cx| build(window, cx))
    })
    .ok()
}

// ---------------------------------------------------------------------------
// 1. InsertFallbackCard (1:1 translation of InsertFallbackCard.tsx)
// ---------------------------------------------------------------------------

pub(super) struct InsertFallbackPanel {
    text: String,
    catalog: Catalog,
    dark: bool,
    copied: bool,
    hovered: bool,
    dismiss_task: Option<gpui::Task<()>>,
    copy_task: Option<gpui::Task<()>>,
}

impl InsertFallbackPanel {
    fn schedule_dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.hovered {
            self.dismiss_task = None;
            return;
        }
        let timer = gpui::Timer::after(FALLBACK_TTL);
        self.dismiss_task = Some(cx.spawn_in(window, async move |view, cx| {
            timer.await;
            let _ = view.update_in(cx, |view, window, _| {
                if !view.hovered {
                    window.remove_window();
                }
            });
        }));
    }
}

impl Render for InsertFallbackPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        native::panel_input(window, true);
        let (bg, border, ink, _muted, btn_sec, btn_pri) = card_colors(self.dark);
        let copy_label = if self.copied {
            self.catalog.text("insertFallbackCard.copied")
        } else {
            self.catalog.text("insertFallbackCard.copy")
        };
        let dismiss_label = self.catalog.text("insertFallbackCard.dismiss");

        div()
            .id("insert-fallback-root")
            .size_full()
            .p(px(12.))
            .flex()
            .flex_col()
            .justify_end()
            .on_hover(cx.listener(|view, &hovered, window, cx| {
                view.hovered = hovered;
                view.schedule_dismiss(window, cx);
                cx.notify();
            }))
            .child(
                div()
                    .w_full()
                    .rounded(px(16.))
                    .p(px(12.))
                    .bg(rgba(bg))
                    .border_1()
                    .border_color(rgba(border))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .id("fallback-text-scroll")
                            .max_h(px(144.))
                            .overflow_y_scroll()
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .text_color(rgba(ink))
                            .child(self.text.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                div()
                                    .id("fallback-copy")
                                    .flex_1()
                                    .h(px(30.))
                                    .px(px(12.))
                                    .rounded(px(999.))
                                    .bg(rgba(btn_pri))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(gpui::white())
                                    .hover(|s| s.opacity(0.9))
                                    .child(copy_label)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            view.text.clone(),
                                        ));
                                        view.copied = true;
                                        let timer = gpui::Timer::after(COPIED_FEEDBACK);
                                        view.copy_task =
                                            Some(cx.spawn_in(window, async move |view, cx| {
                                                timer.await;
                                                let _ = view.update(cx, |view, cx| {
                                                    view.copied = false;
                                                    cx.notify();
                                                });
                                            }));
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .id("fallback-dismiss")
                                    .h(px(30.))
                                    .px(px(12.))
                                    .rounded(px(999.))
                                    .bg(rgba(btn_sec))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgba(ink))
                                    .hover(|s| s.opacity(0.85))
                                    .child(dismiss_label)
                                    .on_click(|_, window, _| window.remove_window()),
                            ),
                    )
                    .with_animation(
                        "fallback-card-in",
                        Animation::new(Duration::from_millis(240))
                            .with_easing(gpui::ease_out_quint()),
                        |el, t| el.opacity(t).relative().top(px((1.0 - t) * 8.0)),
                    ),
            )
    }
}

// ---------------------------------------------------------------------------
// 2. VocabSuggestionCard (1:1 translation of VocabSuggestionCard.tsx)
// ---------------------------------------------------------------------------

pub(super) struct VocabSuggestionPanel {
    backend: Arc<OpenLessBackend>,
    suggestions: Vec<PendingCorrection>,
    catalog: Catalog,
    dark: bool,
    expiry_task: Option<gpui::Task<()>>,
}

impl VocabSuggestionPanel {
    fn schedule_expiry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let earliest = self
            .suggestions
            .iter()
            .map(|s| s.expires_at_ms)
            .min()
            .unwrap_or(now_ms);
        let wait_ms = (earliest - now_ms).max(50) as u64;
        let timer = gpui::Timer::after(Duration::from_millis(wait_ms));
        self.expiry_task = Some(cx.spawn_in(window, async move |view, cx| {
            timer.await;
            let _ = view.update_in(cx, |view, window, cx| {
                let now_ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                let mut expired = Vec::new();
                view.suggestions.retain(|s| {
                    if s.expires_at_ms <= now_ms {
                        expired.push(s.id.clone());
                        false
                    } else {
                        true
                    }
                });
                for id in expired {
                    let _ = view.backend.reject_pending_correction(&id);
                }
                if view.suggestions.is_empty() {
                    window.remove_window();
                } else {
                    view.schedule_expiry(window, cx);
                    cx.notify();
                }
            });
        }));
    }
}

impl Render for VocabSuggestionPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        native::panel_input(window, true);
        if self.suggestions.is_empty() {
            window.on_next_frame(|window, _| window.remove_window());
            return div().size_full();
        }
        let (bg, border, ink, muted, btn_sec, btn_pri) = card_colors(self.dark);
        let from_observed = self
            .suggestions
            .iter()
            .all(|s| s.observation_id.is_some());
        let title = self.catalog.text(if from_observed {
            "historyLearning.observed"
        } else {
            "vocabCard.title"
        });

        let mut rows = div()
            .id("vocab-rows-scroll")
            .max_h(px(196.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(8.));
        for (idx, item) in self.suggestions.iter().enumerate() {
            let accept_id = item.id.clone();
            let reject_id = item.id.clone();
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_h(px(28.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_size(px(12.5))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_shrink()
                                    .text_color(rgba(muted))
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(item.pattern.clone()),
                            )
                            .child(div().flex_shrink_0().text_color(rgba(muted)).child("→"))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_shrink()
                                    .text_color(rgba(ink))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(item.replacement.clone()),
                            ),
                    )
                    .child(
                        div()
                            .id(("vocab-accept", idx))
                            .size(px(26.))
                            .rounded_full()
                            .bg(rgba(btn_pri))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.9))
                            .child(
                                crate::assets::icon("check")
                                    .size(px(13.))
                                    .text_color(gpui::white()),
                            )
                            .on_click(cx.listener(move |view, _, window, cx| {
                                let _ = view.backend.accept_pending_correction(&accept_id);
                                view.suggestions.retain(|s| s.id != accept_id);
                                if view.suggestions.is_empty() {
                                    window.remove_window();
                                } else {
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        div()
                            .id(("vocab-reject", idx))
                            .size(px(26.))
                            .rounded_full()
                            .bg(rgba(btn_sec))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.85))
                            .child(
                                crate::assets::icon("close")
                                    .size(px(13.))
                                    .text_color(rgba(ink)),
                            )
                            .on_click(cx.listener(move |view, _, window, cx| {
                                let _ = view.backend.reject_pending_correction(&reject_id);
                                view.suggestions.retain(|s| s.id != reject_id);
                                if view.suggestions.is_empty() {
                                    window.remove_window();
                                } else {
                                    cx.notify();
                                }
                            })),
                    ),
            );
        }

        div()
            .size_full()
            .p(px(12.))
            .flex()
            .flex_col()
            .justify_end()
            .child(
                div()
                    .w_full()
                    .rounded(px(16.))
                    .p(px(12.))
                    .bg(rgba(bg))
                    .border_1()
                    .border_color(rgba(border))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgba(muted))
                            .child(title),
                    )
                    .child(rows)
                    .with_animation(
                        "vocab-card-in",
                        Animation::new(Duration::from_millis(240))
                            .with_easing(gpui::ease_out_quint()),
                        |el, t| el.opacity(t).relative().top(px((1.0 - t) * 8.0)),
                    ),
            )
    }
}

// ---------------------------------------------------------------------------
// 3. SelectionPolishNotice (1:1 translation of SelectionPolishNotice in Capsule.tsx)
// ---------------------------------------------------------------------------

pub(super) struct SelectionNoticePanel {
    phase: SelectionPhase,
    catalog: Catalog,
    dark: bool,
    close_task: Option<gpui::Task<()>>,
}

impl SelectionNoticePanel {
    fn schedule_auto_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            self.phase,
            SelectionPhase::Completed | SelectionPhase::Cancelled | SelectionPhase::Failed
        ) {
            let timer = gpui::Timer::after(SELECTION_SETTLE_TTL);
            self.close_task = Some(cx.spawn_in(window, async move |_, cx| {
                timer.await;
                let _ = cx.update(|window, _| window.remove_window());
            }));
        } else {
            self.close_task = None;
        }
    }
}

impl Render for SelectionNoticePanel {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        native::panel_input(window, false);
        let (bg, border, ink, _muted, _, _) = card_colors(self.dark);
        let (symbol, color, label_key) = match self.phase {
            SelectionPhase::Capturing | SelectionPhase::Applying => {
                ("…", 0x3b82f6ffu32, "capsule.selectionPolish.polishing")
            }
            SelectionPhase::Completed => ("✓", 0x16a34affu32, "capsule.selectionPolish.replaced"),
            SelectionPhase::Cancelled => ("·", ink, "capsule.selectionPolish.noSelection"),
            SelectionPhase::Failed => ("!", 0xdc2626ffu32, "capsule.selectionPolish.failed"),
            SelectionPhase::Idle | SelectionPhase::Preview => {
                window.on_next_frame(|window, _| window.remove_window());
                return div().size_full();
            }
        };
        let edge = if self.phase == SelectionPhase::Failed {
            0xff70666b
        } else {
            border
        };
        let anim_id = ElementId::Name(SharedString::from(format!("sel-notice-{:?}", self.phase)));
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .px(px(14.))
                    .py(px(8.))
                    .rounded_full()
                    .bg(rgba(bg))
                    .border_1()
                    .border_color(rgba(edge))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgba(color))
                    .child(symbol)
                    .child(self.catalog.text(label_key))
                    .with_animation(
                        anim_id,
                        Animation::new(Duration::from_millis(200))
                            .with_easing(gpui::ease_out_quint()),
                        |el, t| el.opacity(t).relative().top(px((1.0 - t) * -4.0)),
                    ),
            )
    }
}

// ---------------------------------------------------------------------------
// Desktop orchestration methods
// ---------------------------------------------------------------------------

impl Desktop {
    pub(super) fn set_floating_cards_theme(&self, cx: &mut Context<Self>) {
        let dark = self.colors.is_dark;
        if let Some(panel) = &self.fallback_card {
            let _ = panel.update(cx, |v, _, cx| {
                v.dark = dark;
                cx.notify();
            });
        }
        if let Some(panel) = &self.vocab_card {
            let _ = panel.update(cx, |v, _, cx| {
                v.dark = dark;
                cx.notify();
            });
        }
        if let Some(panel) = &self.selection_notice {
            let _ = panel.update(cx, |v, _, cx| {
                v.dark = dark;
                cx.notify();
            });
        }
    }

    pub(super) fn dismiss_floating_cards(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = self.fallback_card.take() {
            let _ = panel.update(cx, |_, window, _| window.remove_window());
        }
        if let Some(panel) = self.vocab_card.take() {
            let _ = panel.update(cx, |_, window, _| window.remove_window());
        }
        if let Some(panel) = self.selection_notice.take() {
            let _ = panel.update(cx, |_, window, _| window.remove_window());
        }
    }

    pub(super) fn show_insert_fallback_card(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.trim().is_empty() {
            return;
        }
        if let Some(prev) = self.fallback_card.take() {
            let _ = prev.update(cx, |_, window, _| window.remove_window());
        }
        let Some((display_id, (wx, wy, ww, wh))) = target_display_and_work_area(window, cx) else {
            return;
        };
        // Size tightly to text content so transparent margins never block clicks in other apps.
        let est_lines = ((text.chars().count() as f32 / 24.0).ceil() as f32).clamp(1.0, 8.0);
        let card_w = 340.0f32;
        let card_h = (88.0 + est_lines * 18.0).clamp(112.0, 232.0);
        let bounds = Bounds {
            origin: point(px(wx + ww - card_w - 12.0), px(wy + wh - card_h - 12.0)),
            size: size(px(card_w), px(card_h)),
        };
        let catalog = Catalog::new(&self.settings.locale);
        let dark = self.colors.is_dark;
        self.fallback_card = open_floating_panel(display_id, bounds, true, cx, |window, cx| {
            let mut panel = InsertFallbackPanel {
                text,
                catalog,
                dark,
                copied: false,
                hovered: false,
                dismiss_task: None,
                copy_task: None,
            };
            panel.schedule_dismiss(window, cx);
            panel
        });
    }

    pub(super) fn show_vocab_suggestions(
        &mut self,
        suggestions: Vec<PendingCorrection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if suggestions.is_empty() {
            if let Some(prev) = self.vocab_card.take() {
                let _ = prev.update(cx, |_, window, _| window.remove_window());
            }
            return;
        }
        // Always recreate when item count changes (or when stacking above fallback_card)
        // so the floating window fits tightly without clipping or transparent click-blocking.
        if let Some(prev) = self.vocab_card.take() {
            let _ = prev.update(cx, |_, window, _| window.remove_window());
        }
        let Some((display_id, (wx, wy, ww, wh))) = target_display_and_work_area(window, cx) else {
            return;
        };
        let rows = suggestions.len().clamp(1, 5) as f32;
        let card_w = 340.0f32;
        let card_h = (64.0 + rows * 36.0).min(272.0);
        let bottom_offset = if self.fallback_card.is_some() {
            248.0
        } else {
            12.0
        };
        let bounds = Bounds {
            origin: point(
                px(wx + ww - card_w - 12.0),
                px((wy + wh - card_h - bottom_offset).max(wy + 12.0)),
            ),
            size: size(px(card_w), px(card_h)),
        };
        let backend = self.backend.clone();
        let catalog = Catalog::new(&self.settings.locale);
        let dark = self.colors.is_dark;
        self.vocab_card = open_floating_panel(display_id, bounds, true, cx, |window, cx| {
            let mut panel = VocabSuggestionPanel {
                backend,
                suggestions,
                catalog,
                dark,
                expiry_task: None,
            };
            panel.schedule_expiry(window, cx);
            panel
        });
    }

    pub(super) fn sync_selection_notice(
        &mut self,
        snapshot: &SelectionSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(snapshot.phase, SelectionPhase::Idle | SelectionPhase::Preview) {
            if let Some(prev) = self.selection_notice.take() {
                let _ = prev.update(cx, |_, window, _| window.remove_window());
            }
            return;
        }
        if let Some(existing) = &self.selection_notice {
            let updated = existing.update(cx, |view, window, cx| {
                view.phase = snapshot.phase;
                view.dark = self.colors.is_dark;
                view.schedule_auto_close(window, cx);
                cx.notify();
            });
            if updated.is_ok() {
                return;
            }
            self.selection_notice = None;
        }
        let Some((display_id, (wx, wy, ww, wh))) = target_display_and_work_area(window, cx) else {
            return;
        };
        let pill_w = 320.0f32;
        let pill_h = 56.0f32;
        let bounds = Bounds {
            origin: point(
                px(wx + (ww - pill_w) * 0.5),
                px(wy + wh - pill_h - 18.0),
            ),
            size: size(px(pill_w), px(pill_h)),
        };
        let phase = snapshot.phase;
        let catalog = Catalog::new(&self.settings.locale);
        let dark = self.colors.is_dark;
        self.selection_notice =
            open_floating_panel(display_id, bounds, false, cx, |window, cx| {
                let mut panel = SelectionNoticePanel {
                    phase,
                    catalog,
                    dark,
                    close_task: None,
                };
                panel.schedule_auto_close(window, cx);
                panel
            });
    }
}
