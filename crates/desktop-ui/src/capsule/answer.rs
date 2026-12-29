//! Passive response surface for explicitly opened QA turns. Background turns,
//! edit instructions and late packets must never surface a new window.
use super::{Workspace, regions::Regions};
use crate::{
    locale::Language,
    ui::{OverlayScroll, StreamingText},
    widgets::*,
    window_manager::{self, ManagedOverlay, OverlayAnchor, logical_size_ceil},
};
use gpui::{prelude::*, *};
use openless_core::{CapsuleDisplayMode, QaStateEvent, QaStateKind, SessionId};

#[derive(Default)]
pub(super) struct Answers {
    turn: Option<SessionId>,
    through: u64,
    window: Option<ManagedOverlay<Response>>,
}

#[derive(Debug, PartialEq)]
enum Update<'a> {
    Ignore,
    Close,
    Append(&'a str),
    Finish(&'a str),
}

impl Answers {
    pub(super) fn close(&mut self, cx: &mut App) {
        self.turn = None;
        self.dismiss(cx);
    }

    fn dismiss(&mut self, cx: &mut App) {
        if let Some(window) = self.window.take() {
            window.close(cx);
        }
    }

    fn receive<'a>(
        &mut self,
        id: Option<SessionId>,
        sequence: u64,
        state: &'a QaStateEvent,
    ) -> Update<'a> {
        use QaStateKind::*;
        if sequence <= self.through {
            return Update::Ignore;
        }
        self.through = sequence;
        if state.panel_open == Some(false) || state.kind == Idle {
            self.turn = None;
            return Update::Close;
        }
        let Some(id) = id.filter(|id| state.session_id.as_deref() == Some(&id.to_string())) else {
            return Update::Ignore;
        };
        if matches!(state.kind, Recording | Loading | Thinking) {
            let enabled =
                state.panel_open == Some(true) && state.edit_instruction_mode != Some(true);
            let next = enabled.then_some(id);
            if next != self.turn {
                self.turn = next;
                return Update::Close;
            }
        }
        if self.turn != Some(id) || state.panel_open != Some(true) {
            return Update::Ignore;
        }
        match state.kind {
            AnswerDelta => state
                .chunk
                .as_deref()
                .filter(|s| !s.is_empty())
                .map_or(Update::Ignore, Update::Append),
            Answer => {
                self.turn = None;
                state
                    .messages
                    .as_ref()
                    .and_then(|messages| messages.last())
                    .filter(|last| last.role == "assistant" && !last.content.is_empty())
                    .map_or(Update::Close, |last| Update::Finish(&last.content))
            }
            Cancelled | Error => {
                self.turn = None;
                Update::Close
            }
            _ => Update::Ignore,
        }
    }
}

impl Workspace {
    pub(super) fn answer_event(
        &mut self,
        id: Option<SessionId>,
        sequence: u64,
        state: &QaStateEvent,
        cx: &mut Context<Self>,
    ) {
        let answers = &mut self.overlay.answers;
        if !self.prefs.show_capsule
            || self.overlay.preview
            || self.overlay.audio.is_some()
            || self.overlay.cards.visible()
            || self.overlay.selection.is_some()
        {
            answers.close(cx);
            return;
        }
        let change = answers.receive(id, sequence, state);
        let (text, done) = match change {
            Update::Ignore => return,
            Update::Close => return answers.dismiss(cx),
            Update::Append(text) => (text, false),
            Update::Finish(text) => (text, true),
        };
        if let Some(window) = &answers.window {
            if window
                .handle
                .update(cx, |view, _, cx| {
                    let follow = view.scroll.max_offset().height + view.scroll.offset().y <= px(2.);
                    if done {
                        view.text = text.to_owned();
                    } else {
                        view.text.push_str(text);
                    }
                    view.done = done;
                    if follow {
                        view.scroll.scroll_to_bottom();
                    }
                    cx.notify();
                })
                .is_err()
            {
                // The user closed the preview. Do not reopen on the next token.
                answers.window = None;
                answers.turn = None;
            }
            return;
        }
        if done {
            return;
        }
        let Some(display) = window_manager::targets(CapsuleDisplayMode::CursorScreen, cx)
            .into_iter()
            .next()
        else {
            return;
        };
        let area = window_manager::work_area(display.as_ref());
        let lang = self.lang;
        let p = self.p;
        let scale = window_manager::effective_capsule_scale(&self.scale);
        let text = text.to_owned();
        let dimensions = logical_size_ceil(396. * scale, 272. * scale);
        answers.window = window_manager::open_popup_overlay(
            display.id(),
            area,
            dimensions,
            OverlayAnchor::BottomRight {
                x_gap: 12.,
                y_gap: 12.,
            },
            cx,
            move |w, cx| {
                w.set_rem_size(px(16. * scale));
                cx.new(|_| Response {
                    text,
                    done: false,
                    lang,
                    p,
                    scroll: ScrollHandle::new(),
                    regions: Regions::default(),
                })
            },
        )
        .ok();
    }
}

struct Response {
    text: String,
    done: bool,
    lang: Language,
    p: Palette,
    scroll: ScrollHandle,
    regions: Regions,
}

impl Render for Response {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let body = if self.done {
            paragraph(self.text.clone(), 13.5, p.ink)
                .line_height(dp(21.))
                .flex_shrink_0()
                .into_any_element()
        } else {
            StreamingText::new("answer-text", self.text.clone(), 13.5, p.ink)
                .line_height(dp(21.))
                .flex_shrink_0()
                .into_any_element()
        };
        let card = col()
            .id("qa-response")
            .max_h(relative(1.))
            .w_full()
            .rounded(radius::lg())
            .bg(p.bg)
            .shadow(vec![super::panel::shadow(p.dark)])
            .p(dp(14.))
            .gap(dp(6.))
            .child(
                row()
                    .justify_between()
                    .flex_shrink_0()
                    .child(
                        label(self.lang.t("qa.compact.answer"), 13., p.secondary)
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(
                        p.control("close-response")
                            .size(dp(26.))
                            .named(self.lang.t("qa.closeTooltip"))
                            .child(icon("x", 14., p.muted))
                            .on_press(|_, w, _| w.remove_window()),
                    ),
            )
            .child(
                OverlayScroll::new("answer-scroll", p, col().child(body))
                    .track_scroll(&self.scroll)
                    .fit_content(),
            );
        self.regions.apply(
            col()
                .size_full()
                .p(dp(12.))
                .justify_end()
                .child(self.regions.mark(card)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Answers, QaStateEvent, QaStateKind::*, SessionId, Update};

    #[test]
    fn only_the_open_qa_turn_may_stream_and_late_chunks_never_resurrect_it() {
        let id = SessionId::new();
        let mut answers = Answers::default();
        let mut state = QaStateEvent::simple(Thinking);
        state.session_id = Some(id.to_string());
        answers.receive(Some(id), 1, &state);
        state.kind = AnswerDelta;
        state.panel_open = Some(true);
        state.chunk = Some("👋".into());
        assert_eq!(answers.receive(Some(id), 2, &state), Update::Ignore);
        state.kind = Thinking;
        answers.receive(Some(id), 3, &state);
        state.kind = AnswerDelta;
        assert_eq!(answers.receive(Some(id), 4, &state), Update::Append("👋"));
        assert_eq!(answers.receive(Some(id), 4, &state), Update::Ignore);
        assert_eq!(
            answers.receive(Some(SessionId::new()), 5, &state),
            Update::Ignore
        );
        state.kind = Answer;
        state.messages = Some(vec![openless_core::shared_types::QaChatMessage {
            role: "assistant".into(),
            content: "Finished".into(),
            selection_text: None,
        }]);
        assert_eq!(
            answers.receive(Some(id), 6, &state),
            Update::Finish("Finished")
        );
        state.kind = AnswerDelta;
        assert_eq!(answers.receive(Some(id), 7, &state), Update::Ignore);
        state.panel_open = Some(false);
        assert_eq!(answers.receive(Some(id), 8, &state), Update::Close);
    }
}
