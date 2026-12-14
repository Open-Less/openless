use super::{Desktop, Message};
use crate::{
    locale::Catalog,
    native,
    platform_capsule::{HEIGHT, Model, WIDTH, bottom_gap, capsule_state, terminal},
};
use async_channel::Sender;
use gpui::{
    Bounds, Context, IntoElement, Render, Window, WindowBackgroundAppearance, WindowBounds,
    WindowKind, WindowOptions, div, point, prelude::*, px, rgba, size,
};
use openless_core::{
    DictationInsertStatus, DictationPhase as Phase, DictationResult, DictationStateSnapshot,
    OpenLessBackend, shared_types::CapsuleDisplayMode,
};
use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

pub(super) struct Capsule {
    backend: Arc<OpenLessBackend>,
    sender: Sender<Message>,
    model: Rc<RefCell<Model>>,
    mode: CapsuleDisplayMode,
    wake: Option<gpui::Task<()>>,
}

impl Render for Capsule {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().relative().size_full();
        match self.model.borrow().next_frame_delay() {
            None => {
                self.wake = None;
                window.on_next_frame(|window, _| window.remove_window());
                return root;
            }
            Some(Duration::ZERO) => {
                self.wake = None;
                window.request_animation_frame();
            }
            Some(delay) if self.wake.is_none() => {
                // Dropping a GPUI task cancels it, including on a phase change or close.
                let timer = gpui::Timer::after(delay);
                self.wake = Some(cx.spawn(async move |view, cx| {
                    timer.await;
                    let _ = view.update(cx, |view, cx| {
                        view.wake = None;
                        cx.notify();
                    });
                }));
            }
            Some(_) => {}
        }
        let pointer = native::panel_pointer(window);
        let scene = self.model.borrow_mut().draw(pointer);
        native::panel_input(
            window,
            pointer.is_some_and(|(x, y)| scene.hit(x, y).is_some()),
        );
        for layer in scene.layers {
            let r = layer.rect;
            let (left, top) = if let Some(clip) = layer.clip {
                (r.x - clip.x, r.y - clip.y)
            } else {
                (r.x, r.y)
            };
            let element = div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(r.w))
                .h(px(r.h));
            let painted = if let Some((icon_name, icon_sz)) = layer.icon {
                element
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        crate::assets::icon(icon_name)
                            .size(px(icon_sz))
                            .text_color(rgba(layer.color)),
                    )
            } else if let Some((text, size)) = layer.text {
                element
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .text_size(px(size))
                    .line_height(px(size * 1.35))
                    .text_color(rgba(layer.color))
                    .whitespace_nowrap()
                    .child(text)
            } else {
                element
                    .rounded(px(layer.radius))
                    .bg(rgba(layer.color))
                    .when_some(layer.border, |element, (width, color)| {
                        element.border(px(width)).border_color(rgba(color))
                    })
            };
            root = root.child(if let Some(clip) = layer.clip {
                div()
                    .absolute()
                    .left(px(clip.x))
                    .top(px(clip.y))
                    .w(px(clip.w))
                    .h(px(clip.h))
                    .overflow_hidden()
                    .child(painted)
            } else {
                painted
            });
        }
        for (index, (r, action)) in scene.hits.into_iter().enumerate() {
            root = root.child(
                div()
                    .id(("capsule-action", index))
                    .absolute()
                    .left(px(r.x))
                    .top(px(r.y))
                    .w(px(r.w))
                    .h(px(r.h))
                    .cursor_pointer()
                    .on_hover(cx.listener(|_, _, _, cx| cx.notify()))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.model.borrow_mut().click(
                            action.clone(),
                            view.backend.clone(),
                            view.sender.clone(),
                        );
                        cx.notify();
                    })),
            );
        }
        root
    }
}

impl Desktop {
    pub(super) fn set_capsule_theme(&self, cx: &mut Context<Self>) {
        for panel in &self.capsules {
            let _ = panel.update(cx, |view, _, cx| {
                view.model.borrow_mut().dark = self.colors.is_dark;
                cx.notify();
            });
        }
        self.set_floating_cards_theme(cx);
    }

    pub(super) fn sync_background_jobs(&self, cx: &mut Context<Self>) {
        if let Some(panel) = self.capsules.first() {
            let _ = panel.update(cx, |view, _, cx| {
                let state = view.model.borrow().state.clone();
                view.model
                    .borrow_mut()
                    .update(state, &view.backend.get_preferences(), &view.backend);
                cx.notify();
            });
            for other in self.capsules.iter().skip(1) {
                let _ = other.update(cx, |_, _, cx| cx.notify());
            }
        }
    }

    pub(super) fn update_transcript(&self, cx: &mut Context<Self>) {
        if let Some(panel) = self.capsules.first() {
            let _ = panel.update(cx, |view, _, cx| {
                let mut model = view.model.borrow_mut();
                if terminal(model.state.phase) {
                    return;
                }
                model.transcript = self.transcript.text().to_owned();
                cx.notify();
            });
            for other in self.capsules.iter().skip(1) {
                let _ = other.update(cx, |_, _, cx| cx.notify());
            }
        }
    }

    pub(super) fn capsule_receipt(&self, result: &DictationResult, cx: &mut Context<Self>) {
        if let Some(panel) = self.capsules.first() {
            let _ = panel.update(cx, |view, _, cx| {
                let mut model = view.model.borrow_mut();
                if model.session != result.session_id {
                    return;
                }
                match result.inserted {
                    DictationInsertStatus::Inserted | DictationInsertStatus::PasteSent => {
                        let text = if result.polished_text.is_empty() {
                            &result.raw_text
                        } else {
                            &result.polished_text
                        };
                        model.receipt = Some(
                            model
                                .catalog
                                .text("capsule.inserted")
                                .replace("{{count}}", &text.chars().count().to_string()),
                        );
                    }
                    DictationInsertStatus::CopiedFallback => {
                        let shortcut = if cfg!(target_os = "macos") {
                            "⌘V"
                        } else {
                            "Ctrl+V"
                        };
                        model.receipt = Some(
                            model
                                .catalog
                                .text("history.copiedFallback")
                                .replace("{{shortcut}}", shortcut),
                        );
                    }
                    _ => {}
                }
                let mut state = model.state.clone();
                state.phase = Phase::Completed;
                model.update(state, &view.backend.get_preferences(), &view.backend);
                cx.notify();
            });
            // Panels share a model, but a sleeping panel needs its own invalidation.
            for other in self.capsules.iter().skip(1) {
                let _ = other.update(cx, |_, _, cx| cx.notify());
            }
        }
    }

    pub(super) fn reconcile_capsule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = capsule_state(self.backend.snapshot(), self.session);
        self.apply_capsule(state, window, cx);
    }

    pub(super) fn sync_capsule(
        &mut self,
        state: DictationStateSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Late events from another job must not replace the foreground session.
        // A snapshot reconciliation, in contrast, can recover a missed start.
        if self.session.is_some()
            && state.session_id != self.session
            && !matches!(
                state.phase,
                Phase::Starting | Phase::Recording | Phase::Idle
            )
        {
            return;
        }
        self.apply_capsule(state, window, cx);
    }

    fn apply_capsule(
        &mut self,
        state: DictationStateSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(state.phase, Phase::Starting | Phase::Recording) {
            self.dismiss_floating_cards(cx);
        }
        if state.session_id != self.session {
            self.transcript = Default::default();
            self.session = state.session_id;
        }
        let prefs = self.backend.get_preferences();
        let mode = prefs
            .capsule_display_mode_v2
            .unwrap_or(prefs.capsule_display_mode);
        let visible = prefs.show_capsule && state.phase != Phase::Idle;
        let mut existing = None;
        self.capsules.retain(|panel| {
            panel
                .update(cx, |view, window, cx| {
                    let keep_receipt = prefs.show_capsule
                        && state.phase == Phase::Idle
                        && view.mode == mode
                        && {
                            let model = view.model.borrow();
                            terminal(model.state.phase) && model.next_frame_delay().is_some()
                        };
                    if keep_receipt {
                        return true;
                    }
                    if !visible
                        || Some(view.model.borrow().session) != state.session_id
                        || view.mode != mode
                    {
                        window.remove_window();
                        return false;
                    }
                    existing = Some(view.model.clone());
                    if view.model.borrow().needs_repaint(&state, &prefs) {
                        cx.notify();
                    }
                    true
                })
                .unwrap_or(false)
        });
        if let Some(model) = existing {
            model.borrow_mut().update(state, &prefs, &self.backend);
            return;
        }
        let Some(session) = state
            .session_id
            .filter(|_| visible && (!terminal(state.phase) || state.phase == Phase::Failed))
        else {
            return;
        };
        let mut model = Model::new(session, Catalog::new(&self.settings.locale));
        model.dark = self.colors.is_dark;
        model.update(state, &prefs, &self.backend);
        model.transcript = self.transcript.text().to_owned();
        let model = Rc::new(RefCell::new(model));
        let mut displays = cx.displays();
        if mode != CapsuleDisplayMode::AllScreens {
            let display = if mode == CapsuleDisplayMode::PrimaryScreen {
                cx.primary_display()
            } else {
                let target =
                    native::panel_display(mode == CapsuleDisplayMode::ForegroundWindowScreen);
                displays
                    .iter()
                    .find(|d| u32::from(d.id()) == target)
                    .cloned()
            };
            displays = display
                .or_else(|| window.display(cx))
                .or_else(|| cx.primary_display())
                .into_iter()
                .collect();
        }
        for display in displays {
            let display_id = display.id();
            let area = display.bounds();
            let dimensions = size(px(WIDTH as f32), px(HEIGHT as f32));
            let gap = bottom_gap(prefs.capsule_style);
            // Position centered horizontally at the bottom of the display's work area
            // (excluding Dock on macOS / taskbar on Windows), matching official `capsule_placement`.
            let (work_x, work_y, work_w, work_h) = native::panel_work_area(display_id).unwrap_or((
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
            let origin = point(
                px(work_x + (work_w - WIDTH as f32) * 0.5),
                px(work_y + work_h - HEIGHT as f32 - gap),
            );
            let panel_bounds = Bounds {
                origin,
                size: dimensions,
            };
            let options = WindowOptions {
                display_id: Some(display_id),
                window_bounds: Some(WindowBounds::Windowed(panel_bounds)),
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
            let panel = Capsule {
                backend: self.backend.clone(),
                sender: self.sender.clone(),
                model: model.clone(),
                mode,
                wake: None,
            };
            match cx.open_window(options, move |window, cx| {
                native::show_panel_at(window, display_id, panel_bounds);
                window.on_next_frame(move |window, _| {
                    native::show_panel_at(window, display_id, panel_bounds);
                });
                cx.new(|_| panel)
            }) {
                Ok(handle) => self.capsules.push(handle),
                Err(error) => self.notice = Some(error.to_string()),
            }
        }
    }
}
