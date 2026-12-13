use async_channel::Sender;
use gpui::{
    Bounds, Context, IntoElement, Render, Window, WindowBackgroundAppearance, WindowBounds,
    WindowKind, WindowOptions, div, point, prelude::*, px, rgb, rgba, size,
};
use openless_core::{DictationPhase, DictationStateSnapshot, OpenLessBackend, SessionId};
use std::sync::Arc;

use super::{Desktop, Message};

pub(super) struct Capsule {
    backend: Arc<OpenLessBackend>,
    sender: Sender<Message>,
    session: SessionId,
    state: DictationStateSnapshot,
    transcript: String,
    processing: String,
    stopping: bool,
}

impl Capsule {
    fn finish(&mut self, cancel: bool, _: &mut Window, cx: &mut Context<Self>) {
        if !cancel && (self.stopping || self.state.phase != DictationPhase::Recording) {
            return;
        }
        self.stopping = true;
        let backend = self.backend.clone();
        let session = self.session;
        let sender = self.sender.clone();
        tokio::spawn(async move {
            let outcome = if cancel {
                backend.cancel_dictation(Some(session)).await
            } else {
                backend.stop_dictation_session(session).await.map(|_| ())
            };
            if let Err(error) = outcome {
                let _ = sender.send(Message::Failure(error.to_string())).await;
                let _ = sender.send(Message::Resync).await;
            }
        });
        cx.notify();
    }
}

impl Render for Capsule {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut pill = div()
            .flex()
            .items_center()
            .justify_center()
            .gap_3()
            .rounded_full()
            .px_3()
            .h(px(44.))
            .bg(rgba(0x18181bf5))
            .text_color(rgb(0xffffff))
            .shadow_lg()
            .child(
                div()
                    .id("cancel")
                    .cursor_pointer()
                    .px_2()
                    .child("×")
                    .on_click(cx.listener(|view, _, window, cx| view.finish(true, window, cx))),
            );
        if self.state.phase == DictationPhase::Recording && !self.stopping {
            let level = self.state.level.clamp(0., 1.);
            let mut wave = div().flex().items_center().gap(px(3.)).h(px(26.));
            for weight in [0.3, 0.7, 0.9, 0.6, 1., 0.4, 0.7, 0.5, 0.25] {
                wave = wave.child(
                    div()
                        .rounded_full()
                        .w(px(3.))
                        .h(px(3. + weight * level * 21.))
                        .bg(rgb(0xffffff)),
                );
            }
            let seconds = self.state.elapsed_ms / 1000;
            pill = pill
                .child(wave)
                .child(format!("{}:{:02}", seconds / 60, seconds % 60))
                .child(
                    div()
                        .id("stop")
                        .cursor_pointer()
                        .p_2()
                        .rounded_full()
                        .bg(rgb(0xffffff))
                        .child(div().size(px(10.)).rounded(px(2.)).bg(rgb(0x18181b)))
                        .on_click(
                            cx.listener(|view, _, window, cx| view.finish(false, window, cx)),
                        ),
                );
        } else {
            pill = pill.child(self.processing.clone());
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_end()
            .pb_2()
            .gap_2()
            .text_size(px(13.))
            .when(!self.transcript.is_empty(), |view| {
                view.child(
                    div()
                        .truncate()
                        .max_w_full()
                        .rounded_lg()
                        .bg(rgba(0x18181bef))
                        .text_color(rgb(0xffffff))
                        .px_3()
                        .py_1()
                        .child(self.transcript.clone()),
                )
            })
            .child(pill)
    }
}

impl Desktop {
    pub(super) fn sync_capsule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.backend.snapshot().dictation;
        let visible = matches!(
            state.phase,
            DictationPhase::Starting
                | DictationPhase::Recording
                | DictationPhase::Transcribing
                | DictationPhase::Polishing
                | DictationPhase::Inserting
        );
        if self.session != state.session_id || !visible {
            self.transcript = Default::default();
            self.session = state.session_id;
            if let Some(pill) = self.capsule.take() {
                let _ = pill.update(cx, |_, window, _| window.remove_window());
            }
        }
        let Some(session) = state.session_id else {
            return;
        };
        if !visible || !self.backend.get_preferences().show_capsule {
            return;
        }
        let transcript = self.transcript.text().to_owned();
        if let Some(pill) = self.capsule {
            if pill
                .update(cx, |view, _, cx| {
                    view.state = state.clone();
                    view.transcript = transcript.clone();
                    cx.notify();
                })
                .is_ok()
            {
                return;
            }
        }
        let Some(display) = window.display(cx) else {
            return;
        };
        let area = display.bounds();
        let dimensions = size(px(400.), px(96.));
        let origin = point(
            area.origin.x + (area.size.width - dimensions.width) / 2.,
            area.origin.y + area.size.height - dimensions.height - px(72.),
        );
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin,
                size: dimensions,
            })),
            titlebar: None,
            focus: false,
            is_resizable: false,
            is_minimizable: false,
            kind: WindowKind::PopUp,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        let pill = Capsule {
            backend: self.backend.clone(),
            sender: self.sender.clone(),
            session,
            state,
            transcript,
            stopping: false,
            processing: self.t("capsule.transcribing"),
        };
        match cx.open_window(options, move |_, cx| cx.new(|_| pill)) {
            Ok(handle) => self.capsule = Some(handle),
            Err(error) => self.notice = Some(error.to_string()),
        }
    }
}
