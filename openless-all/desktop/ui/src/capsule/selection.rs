use crate::tool_window::ToolWindow;
use crate::{Desktop, locale::Language, shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use gpui_component::input::{Input, InputState};
use openless_core::{SelectionPhase as Phase, SelectionSnapshot, SessionId};
use std::sync::Arc;

pub(super) struct Preview {
    id: SessionId,
    window: ToolWindow<Draft>,
}
impl Preview {
    pub(super) fn dismiss(self, cx: &mut App) {
        self.window.dismiss(cx);
    }
}
pub(crate) struct Draft {
    desktop: Arc<Desktop>,
    id: SessionId,
    source: SharedString,
    input: Entity<InputState>,
    error: Option<SharedString>,
    busy: bool,
    lang: Language,
    p: Palette,
}
impl Workspace {
    pub(crate) fn sync_selection_window(&mut self, cx: &mut Context<Self>) {
        let core = self.desktop.core.clone();
        self.overlay.selection_request = self.overlay.selection_request.wrapping_add(1);
        let request = self.overlay.selection_request;
        self.work(
            cx,
            async move { Ok(core.services().selection.snapshot().await?) },
            move |s, result, cx| {
                if request != s.overlay.selection_request {
                    return;
                }
                match result {
                    Ok(snapshot) => s.selection_window(&snapshot, cx),
                    Err(error) => s.toast(error.to_string(), true, cx),
                }
            },
        );
    }
    pub(super) fn selection_window(
        &mut self,
        selection: &SelectionSnapshot,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = &self.overlay.selection {
            if selection.session_id == Some(view.id)
                && matches!(selection.phase, Phase::Preview | Phase::Applying)
            {
                return;
            }
            if matches!(
                selection.phase,
                Phase::Completed | Phase::Failed | Phase::Cancelled
            ) && selection.session_id != Some(view.id)
            {
                return;
            }
            if let Some(previous) = self.overlay.selection.take() {
                previous.window.dismiss(cx);
            }
        }
        if selection.phase != Phase::Preview {
            return;
        }
        let (Some(id), Some(result)) = (selection.session_id, selection.preview_text.clone())
        else {
            return;
        };
        match Draft::open(
            self.desktop.clone(),
            id,
            selection.source_text.clone().unwrap_or_default(),
            result,
            self.lang,
            self.p,
            cx,
        ) {
            Ok(window) => {
                self.overlay.selection = Some(Preview { id, window });
                if self
                    .overlay
                    .frame
                    .as_ref()
                    .is_some_and(|f| f.state.selection_polish && !f.leaving)
                {
                    self.dismiss_after(0, cx);
                }
            }
            Err(e) => {
                self.toast(e.to_string(), true, cx);
                let core = self.desktop.core.clone();
                tokio::spawn(async move {
                    let _ = core.services().selection.cancel(Some(id)).await;
                });
            }
        }
    }
}
impl Drop for Draft {
    fn drop(&mut self) {
        if !self.busy
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let id = self.id;
            let core = self.desktop.core.clone();
            runtime.spawn(async move {
                let api = &core.services().selection;
                if let Ok(state) = api.snapshot().await
                    && state.session_id == Some(id)
                    && state.phase == Phase::Preview
                {
                    let _ = api.cancel(Some(id)).await;
                }
            });
        }
    }
}
impl Draft {
    pub(crate) fn open(
        desktop: Arc<Desktop>,
        id: SessionId,
        source: String,
        result: String,
        lang: Language,
        p: Palette,
        cx: &mut App,
    ) -> anyhow::Result<ToolWindow<Self>> {
        ToolWindow::open(
            lang.t("selectionPolishPreview.title"),
            [605., 462.],
            [390., 315.],
            cx,
            move |w, cx| {
                let input = cx.new(|cx| {
                    InputState::new(w, cx)
                        .multi_line(true)
                        .default_value(result)
                });
                #[cfg(not(target_os = "linux"))]
                input.update(cx, |v, cx| v.focus(w, cx));
                Draft {
                    desktop,
                    id,
                    source: source.into(),
                    input,
                    error: None,
                    busy: false,
                    lang,
                    p,
                }
            },
            |draft, _, _| !draft.busy,
        )
    }

    fn confirm(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let text = self.input.read(cx).value().to_string();
        if text.trim().is_empty() {
            self.input.update(cx, |v, cx| v.focus(w, cx));
            return;
        }
        self.busy = true;
        self.error = None;
        let core = self.desktop.core.clone();
        let id = self.id;
        let task = tokio::spawn(async move {
            core.services().selection.confirm(id, Some(text)).await
        });
        cx.spawn_in(w, async move |view, cx| {
            let result = task.await;
            let _ = view.update_in(cx, |s, w, cx| match result {
                Ok(Ok(())) => w.remove_window(),
                Ok(Err(error)) => {
                    let settled = matches!(
                        error.code,
                        openless_core::BackendErrorCode::Cancelled
                            | openless_core::BackendErrorCode::InvalidState
                            | openless_core::BackendErrorCode::InvalidArgument
                            | openless_core::BackendErrorCode::Busy
                            | openless_core::BackendErrorCode::OutcomeUnknown
                    );
                    let (phase, text) = crate::selection_voice::map_selection_error(s.lang, &error);
                    if settled {
                        let _ = s
                            .desktop
                            .messages
                            .try_send(crate::HostMessage::SelectionNotice(phase, text));
                        w.remove_window();
                    } else {
                        s.busy = false;
                        s.error = Some(text);
                        cx.notify();
                    }
                }
                Err(_) => {
                    s.busy = false;
                    s.error = Some(s.lang.t("common.operationFailed"));
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify()
    }
}
impl Render for Draft {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let l = self.lang;
        let body = col()
            .size_full()
            .p(dp(22.))
            .bg(p.bg)
            .gap(dp(12.))
            .capture_action(cx.listener(|s, _: &crate::Close, w, cx| {
                cx.stop_propagation();
                if !s.busy {
                    w.remove_window();
                }
            }))
            .capture_key_down(cx.listener(|s, event: &KeyDownEvent, w, cx| {
                if s.busy {
                    return;
                }
                if event.keystroke.key == "escape" {
                    w.remove_window();
                    cx.stop_propagation()
                } else if event.keystroke.key == "enter" && event.keystroke.modifiers.secondary() {
                    s.confirm(w, cx);
                    cx.stop_propagation()
                }
            }))
            .child(paragraph(
                l.t("selectionPolishPreview.subtitle"),
                13.,
                p.secondary,
            ))
            .child(
                col()
                    .id("source")
                    .max_h(dp(76.))
                    .overflow_y_scroll()
                    .child(paragraph(
                        format!(
                            "{}{}",
                            l.t("selectionPolishPreview.sourcePrefix"),
                            self.source
                        ),
                        13.,
                        p.muted,
                    )),
            )
            .child(
                label(l.t("selectionPolishPreview.resultLabel"), 13., p.ink)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(crate::access::input(
                div()
                    .min_h_0()
                    .flex_1()
                    .child(Input::new(&self.input).size_full().disabled(self.busy)),
                &self.input,
                l.t("selectionPolishPreview.resultLabel"),
                false,
                self.busy,
            ))
            .when_some(self.error.clone(), |d, text| {
                d.child(paragraph(text, 13., p.red))
            })
            .child(
                row()
                    .justify_end()
                    .gap(dp(9.))
                    .child(
                        p.button("cancel", l.t("selectionPolishPreview.cancel"))
                            .on_press(cx.listener(|s, _, w, _| {
                                if !s.busy {
                                    w.remove_window()
                                }
                            })),
                    )
                    .child(
                        p.primary(
                            "apply",
                            l.t(if self.busy {
                                "common.loading"
                            } else {
                                "selectionPolishPreview.confirmReplace"
                            }),
                        )
                        .on_press(cx.listener(|s, _, w, cx| s.confirm(w, cx))),
                    ),
            );
        crate::access::root(body, self.id.to_string())
    }
}
