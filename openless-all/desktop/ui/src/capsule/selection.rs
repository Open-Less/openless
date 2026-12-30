use crate::tool_window::ToolWindow;
use crate::{Desktop, locale::Language, shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use gpui_component::input::{Input, InputState};
use openless_core::{SelectionPhase as Phase, SelectionSnapshot, SessionId};
use std::sync::Arc;

pub(super) struct Preview {
    pub(super) id: SessionId,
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
    pub(crate) fn has_selection_preview(&self, id: SessionId) -> bool {
        self.overlay.selection.as_ref().is_some_and(|v| v.id == id)
    }

    pub(crate) fn selection_confirm_closed(&mut self, id: SessionId) {
        if self.overlay.selection.as_ref().is_some_and(|v| v.id == id) {
            self.overlay.selection = None;
        }
    }

    pub(crate) fn restore_selection_preview(
        &mut self,
        id: SessionId,
        source: SharedString,
        text: String,
        error: SharedString,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = &self.overlay.selection {
            if view.id != id {
                return;
            }
            if let Some(previous) = self.overlay.selection.take() {
                previous.window.dismiss(cx);
            }
        }
        match Draft::open_with_error(
            self.desktop.clone(),
            id,
            source.to_string(),
            text,
            Some(error),
            self.lang,
            self.p,
            cx,
        ) {
            Ok(window) => {
                self.overlay.selection = Some(Preview { id, window });
            }
            Err(e) => {
                self.toast(e.to_string(), true, cx);
            }
        }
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
        Self::open_with_error(desktop, id, source, result, None, lang, p, cx)
    }

    pub(crate) fn open_with_error(
        desktop: Arc<Desktop>,
        id: SessionId,
        source: String,
        result: String,
        error: Option<SharedString>,
        lang: Language,
        p: Palette,
        cx: &mut App,
    ) -> anyhow::Result<ToolWindow<Self>> {
        // Draft-only: transparent window background so the rounded,
        // clipped root below cuts the window corners. The generic
        // `ToolWindow::open` (opaque) is unchanged for other callers.
        ToolWindow::open_transparent(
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
                    error,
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
            self.error = Some(self.lang.t("desktop.emptyTextError"));
            self.input.update(cx, |v, cx| v.focus(w, cx));
            cx.notify();
            return;
        }
        self.busy = true;
        self.error = None;
        let core = self.desktop.core.clone();
        let messages = self.desktop.messages.clone();
        let lang = self.lang;
        let id = self.id;
        let source = self.source.clone();
        // Close the preview window before confirming so OS focus returns cleanly
        // to the original target window before reactivation/paste runs.
        w.remove_window();
        let _ = messages.try_send(crate::HostMessage::SelectionConfirmClosed(id));
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            if let Err(error) = core.services().selection.confirm(id, Some(text.clone())).await {
                let (phase, notice) = crate::selection_voice::map_selection_error(lang, &error);
                log::warn!(
                    "Selection polish preview confirm failed ({:?}): {}",
                    error.code,
                    error.message
                );
                let recoverable = core
                    .services()
                    .selection
                    .snapshot()
                    .await
                    .is_ok_and(|snap| snap.session_id == Some(id) && snap.phase == Phase::Preview);
                if recoverable {
                    let _ = messages.try_send(crate::HostMessage::SelectionRestorePreview {
                        id,
                        source,
                        text,
                        error: notice,
                    });
                } else {
                    let _ = messages.try_send(crate::HostMessage::SelectionNotice(phase, notice));
                }
            }
        });
    }
}
impl Render for Draft {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let l = self.lang;
        let body = col()
            .size_full()
            .p(dp(22.))
            .occlude()
            .rounded(radius::dialog())
            .overflow_hidden()
            .bg(p.bg)
            .border_1()
            .border_color(p.line)
            .shadow(vec![BoxShadow {
                offset: point(px(0.), px(10.)),
                blur_radius: px(32.),
                spread_radius: px(-8.),
                color: if p.dark {
                    black().opacity(0.45)
                } else {
                    rgba(0x0f172a26).into()
                },
            }])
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
            .child(crate::motion::Disclosure {
                id: "selection-draft-error".into(),
                body: self
                    .error
                    .clone()
                    .map(|text| div().child(paragraph(text, 13., p.red))),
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
                    .child({
                        let settled = l.t("selectionPolishPreview.confirmReplace");
                        let name = l.t(if self.busy {
                            "common.loading"
                        } else {
                            "selectionPolishPreview.confirmReplace"
                        });
                        p.morph(
                            "selection-apply-morph",
                            p.solid("apply", p.ink)
                                .named(name)
                                .when_else(
                                    self.busy,
                                    |d| d.opacity(0.6).cursor_default(),
                                    |d| d.on_press(cx.listener(|s, _, w, cx| s.confirm(w, cx))),
                                ),
                            settled,
                            p.bg,
                        )
                        .pad_x(16.)
                        .busy(self.busy)
                    }),
            );
        crate::access::root(body, self.id.to_string())
    }
}
