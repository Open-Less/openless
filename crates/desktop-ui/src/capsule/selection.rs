use crate::window_manager::ToolWindow;
use crate::{Desktop, locale::Language, shell::Workspace, widgets::*};
use gpui::{prelude::*, *};
use gpui_component::{
    Sizable, Size,
    input::{Input, InputEvent, InputState},
    spinner::Spinner,
};
use openless_core::{SelectionPhase as Phase, SelectionSnapshot, SessionId};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum DraftAction {
    Idle,
    Revising,
    Confirming,
}

pub(super) struct Preview {
    pub(super) id: SessionId,
    window: ToolWindow<Draft>,
    cancel_on_drop: Arc<AtomicBool>,
}

impl Preview {
    pub(super) fn dismiss(self, cx: &mut App) {
        self.window.dismiss(cx);
    }

    fn dismiss_without_cancel(self, cx: &mut App) {
        self.cancel_on_drop.store(false, Ordering::Release);
        self.window.dismiss(cx);
    }
}

pub(crate) struct Draft {
    desktop: Arc<Desktop>,
    id: SessionId,
    source: SharedString,
    input: Entity<InputState>,
    instruction: Entity<InputState>,
    error: Option<SharedString>,
    action: DraftAction,
    can_undo: bool,
    can_redo: bool,
    revision_seq: u64,
    revision_abort: Option<tokio::task::AbortHandle>,
    cancel_on_drop: Arc<AtomicBool>,
    lang: Language,
    p: Palette,
    _instruction_sub: Subscription,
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
                // Reopening the same session after a recoverable write failure
                // must never cancel it from the superseded Draft's Drop hook.
                previous.dismiss_without_cancel(cx);
            }
        }
        // Preserve the user's edited text verbatim; only hydrate undo/redo
        // availability from Core's stored revision history.
        let (can_undo, can_redo) = self
            .desktop
            .core
            .services()
            .selection
            .current_preview(id)
            .map(|rev| (rev.can_undo, rev.can_redo))
            .unwrap_or((false, false));
        let cancel_on_drop = Arc::new(AtomicBool::new(true));
        let opened = Draft::open_with_error(
            self.desktop.clone(),
            DraftPayload {
                id,
                source: source.to_string(),
                result: text,
                error: Some(error),
                can_undo,
                can_redo,
                cancel_on_drop: cancel_on_drop.clone(),
            },
            self.lang,
            self.p,
            cx,
        );
        self.finish_selection_preview_open(id, opened, cancel_on_drop, cx);
    }

    fn finish_selection_preview_open(
        &mut self,
        id: SessionId,
        opened: anyhow::Result<ToolWindow<Draft>>,
        cancel_on_drop: Arc<AtomicBool>,
        cx: &mut Context<Self>,
    ) {
        match opened {
            Ok(window) => {
                self.overlay.selection = Some(Preview {
                    id,
                    window,
                    cancel_on_drop,
                });
                if self.overlay.selection_pending == Some(id) {
                    self.overlay.selection_pending = None;
                }
                let session_id = id.to_string();
                if self.overlay.frame.as_ref().is_some_and(|f| {
                    f.state.selection_polish && !f.leaving && f.session_id == session_id
                }) {
                    self.dismiss_after(0, cx);
                }
            }
            Err(e) => {
                self.toast(e.to_string(), true, cx);
                if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                    let core = self.desktop.core.clone();
                    runtime.spawn(async move {
                        let _ = core.services().selection.cancel(Some(id)).await;
                    });
                }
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
                if selection.session_id == Some(previous.id)
                    && matches!(
                        selection.phase,
                        Phase::Idle | Phase::Completed | Phase::Failed | Phase::Cancelled
                    )
                {
                    previous.dismiss_without_cancel(cx);
                } else {
                    previous.dismiss(cx);
                }
            }
        }
        if selection.phase != Phase::Preview {
            return;
        }
        let Some(id) = selection.session_id else {
            return;
        };
        let (result, can_undo, can_redo) =
            match self.desktop.core.services().selection.current_preview(id) {
                Ok(revision) => (revision.text, revision.can_undo, revision.can_redo),
                Err(error) => {
                    let (phase, notice) =
                        crate::selection_voice::map_selection_error(self.lang, &error);
                    log::warn!(
                        "Selection preview lookup failed (category={}, code={:?}, retryable={})",
                        crate::selection_voice::selection_error_category(&error),
                        error.code,
                        error.retryable
                    );
                    if !crate::selection_voice::is_silent_cancel(&error) {
                        self.selection_notice_with_phase(phase, notice, cx);
                    }
                    return;
                }
            };
        let cancel_on_drop = Arc::new(AtomicBool::new(true));
        let opened = Draft::open(
            self.desktop.clone(),
            id,
            selection.source_text.clone().unwrap_or_default(),
            result,
            can_undo,
            can_redo,
            cancel_on_drop.clone(),
            self.lang,
            self.p,
            cx,
        );
        self.finish_selection_preview_open(id, opened, cancel_on_drop, cx);
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        if let Some(abort) = self.revision_abort.take() {
            abort.abort();
        }
        if self.action != DraftAction::Confirming
            && self.cancel_on_drop.load(Ordering::Acquire)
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

struct DraftPayload {
    id: SessionId,
    source: String,
    result: String,
    error: Option<SharedString>,
    can_undo: bool,
    can_redo: bool,
    cancel_on_drop: Arc<AtomicBool>,
}

impl Draft {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open(
        desktop: Arc<Desktop>,
        id: SessionId,
        source: String,
        result: String,
        can_undo: bool,
        can_redo: bool,
        cancel_on_drop: Arc<AtomicBool>,
        lang: Language,
        p: Palette,
        cx: &mut App,
    ) -> anyhow::Result<ToolWindow<Self>> {
        Self::open_with_error(
            desktop,
            DraftPayload {
                id,
                source,
                result,
                error: None,
                can_undo,
                can_redo,
                cancel_on_drop,
            },
            lang,
            p,
            cx,
        )
    }

    fn open_with_error(
        desktop: Arc<Desktop>,
        payload: DraftPayload,
        lang: Language,
        p: Palette,
        cx: &mut App,
    ) -> anyhow::Result<ToolWindow<Self>> {
        let DraftPayload {
            id,
            source,
            result,
            error,
            can_undo,
            can_redo,
            cancel_on_drop,
        } = payload;
        ToolWindow::open(
            lang.t("selectionPolishPreview.title"),
            [605., 500.],
            [390., 315.],
            cx,
            move |w, cx| {
                let input = cx.new(|cx| {
                    InputState::new(w, cx)
                        .multi_line(true)
                        .default_value(result)
                });
                let instruction = cx.new(|cx| {
                    InputState::new(w, cx)
                        .placeholder(lang.t("selectionPolishPreview.instructionPlaceholder"))
                });
                let instruction_sub = cx.subscribe_in(
                    &instruction,
                    w,
                    |s: &mut Draft, _, ev: &InputEvent, w, cx| match ev {
                        InputEvent::PressEnter { secondary: false } => s.revise(w, cx),
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    },
                );
                input.update(cx, |v, cx| v.focus(w, cx));
                Draft {
                    desktop,
                    id,
                    source: source.into(),
                    input,
                    instruction,
                    error,
                    action: DraftAction::Idle,
                    can_undo,
                    can_redo,
                    revision_seq: 0,
                    revision_abort: None,
                    cancel_on_drop,
                    lang,
                    p,
                    _instruction_sub: instruction_sub,
                }
            },
            |draft, _, _| draft.can_close(),
        )
    }

    fn can_close(&self) -> bool {
        self.action != DraftAction::Confirming
    }

    fn is_busy(&self) -> bool {
        self.action != DraftAction::Idle
    }

    fn apply_revision(
        &mut self,
        text: String,
        can_undo: bool,
        can_redo: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if text.trim().is_empty() {
            log::warn!("Selection polish revision returned empty text (category=empty_output)");
            self.error = Some(self.lang.t("qa.failures.empty_output"));
            return false;
        }
        self.can_undo = can_undo;
        self.can_redo = can_redo;
        self.input.update(cx, |v, cx| v.set_value(text, w, cx));
        self.error = None;
        true
    }

    fn step_version(&mut self, redo: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        if (redo && !self.can_redo) || (!redo && !self.can_undo) {
            return;
        }
        match self
            .desktop
            .core
            .services()
            .selection
            .move_preview(self.id, redo)
        {
            Ok(revision) => {
                self.apply_revision(revision.text, revision.can_undo, revision.can_redo, w, cx);
            }
            Err(error) => {
                let (_, notice) = crate::selection_voice::map_selection_error(self.lang, &error);
                log::warn!(
                    "Selection polish version switch failed (category={}, code={:?}, retryable={})",
                    crate::selection_voice::selection_error_category(&error),
                    error.code,
                    error.retryable
                );
                self.error = Some(notice);
            }
        }
        cx.notify();
    }

    fn revise(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let instruction = self.instruction.read(cx).value().trim().to_string();
        if instruction.is_empty() {
            self.error = Some(self.lang.t("qa.failures.empty_instruction"));
            self.instruction.update(cx, |v, cx| v.focus(w, cx));
            cx.notify();
            return;
        }
        let current_text = self.input.read(cx).value().to_string();
        if current_text.trim().is_empty() {
            self.error = Some(self.lang.t("desktop.emptyTextError"));
            self.input.update(cx, |v, cx| v.focus(w, cx));
            cx.notify();
            return;
        }
        self.action = DraftAction::Revising;
        self.error = None;
        self.revision_seq = self.revision_seq.wrapping_add(1);
        let seq = self.revision_seq;
        let id = self.id;
        let core = self.desktop.core.clone();
        if let Some(abort) = self.revision_abort.take() {
            abort.abort();
        }
        let handle = tokio::spawn(async move {
            core.services()
                .selection
                .revise_preview(id, current_text, instruction)
                .await
        });
        self.revision_abort = Some(handle.abort_handle());
        cx.notify();
        cx.spawn_in(w, async move |view, cx| {
            let outcome = handle.await;
            let _ = view.update_in(cx, |s, w, cx| {
                if s.revision_seq != seq || s.action != DraftAction::Revising || s.id != id {
                    return;
                }
                s.revision_abort = None;
                s.action = DraftAction::Idle;
                match outcome {
                    Ok(Ok(revision)) => {
                        if s.apply_revision(
                            revision.text,
                            revision.can_undo,
                            revision.can_redo,
                            w,
                            cx,
                        ) {
                            s.instruction.update(cx, |v, cx| {
                                v.set_value("", w, cx);
                                v.focus(w, cx);
                            });
                        } else {
                            s.instruction.update(cx, |v, cx| v.focus(w, cx));
                        }
                    }
                    Ok(Err(error)) => {
                        let (_, notice) =
                            crate::selection_voice::map_selection_error(s.lang, &error);
                        log::warn!(
                            "Selection polish revise failed (category={}, code={:?}, retryable={})",
                            crate::selection_voice::selection_error_category(&error),
                            error.code,
                            error.retryable
                        );
                        s.error = Some(notice);
                        s.instruction.update(cx, |v, cx| v.focus(w, cx));
                    }
                    Err(join_error) => {
                        if !join_error.is_cancelled() {
                            log::warn!(
                                "Selection polish revise task failed (category=task_failed)"
                            );
                            s.error = Some(s.lang.t("qa.failures.request_failed"));
                        }
                        s.instruction.update(cx, |v, cx| v.focus(w, cx));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let text = self.input.read(cx).value().to_string();
        if text.trim().is_empty() {
            self.error = Some(self.lang.t("desktop.emptyTextError"));
            self.input.update(cx, |v, cx| v.focus(w, cx));
            cx.notify();
            return;
        }
        self.action = DraftAction::Confirming;
        self.revision_seq = self.revision_seq.wrapping_add(1);
        if let Some(abort) = self.revision_abort.take() {
            abort.abort();
        }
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
                    "Selection polish preview confirm failed (category={}, code={:?}, retryable={})",
                    crate::selection_voice::selection_error_category(&error),
                    error.code,
                    error.retryable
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

    fn version_button(
        p: Palette,
        lang: Language,
        id: &'static str,
        glyph: &'static str,
        label_key: &'static str,
        enabled: bool,
        redo: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let hint = lang.t(label_key);
        row()
            .id(id)
            .named(hint.clone())
            .size(dp(22.))
            .flex_shrink_0()
            .justify_center()
            .rounded(radius::micro())
            .when_else(
                enabled,
                |d| {
                    d.cursor_pointer()
                        .hover(move |s| s.bg(p.hover))
                        .active(move |s| s.bg(p.active))
                        .on_press(cx.listener(move |s, _, w, cx| s.step_version(redo, w, cx)))
                },
                |d| d.opacity(0.35).cursor_default(),
            )
            .child(icon(glyph, 13., if enabled { p.text } else { p.muted }))
            .hover_label(hint)
    }
}

impl Render for Draft {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let l = self.lang;
        let busy = self.is_busy();
        let revising = self.action == DraftAction::Revising;
        let confirming = self.action == DraftAction::Confirming;
        let can_close = self.can_close();
        let can_undo = !busy && self.can_undo;
        let can_redo = !busy && self.can_redo;
        let has_instruction = !self.instruction.read(cx).value().trim().is_empty();
        let send_active = !busy && has_instruction;
        let send_name = l.t(if revising {
            "common.loading"
        } else {
            "qa.composerSend"
        });

        let body = col()
            .size_full()
            .px(dp(18.))
            .py(dp(12.))
            .bg(p.bg)
            .gap(dp(8.))
            .capture_action(cx.listener(|s, _: &crate::Close, w, cx| {
                cx.stop_propagation();
                if s.can_close() {
                    w.remove_window();
                }
            }))
            .capture_key_down(cx.listener(|s, event: &KeyDownEvent, w, cx| {
                if !s.can_close() {
                    return;
                }
                if event.keystroke.key == "escape" {
                    w.remove_window();
                    cx.stop_propagation();
                } else if event.keystroke.key == "enter"
                    && event.keystroke.modifiers.secondary()
                    && !s.is_busy()
                {
                    s.confirm(w, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                paragraph(l.t("selectionPolishPreview.subtitle"), 12., p.secondary)
                    .line_height(dp(16.))
                    .flex_shrink_0(),
            )
            .child(
                col()
                    .id("source")
                    .max_h(dp(40.))
                    .flex_shrink_0()
                    .overflow_y_scroll()
                    .px(dp(10.))
                    .py(dp(5.))
                    .rounded(radius::sm())
                    .bg(p.card)
                    .border_1()
                    .border_color(p.line)
                    .child(
                        paragraph(
                            format!(
                                "{}{}",
                                l.t("selectionPolishPreview.sourcePrefix"),
                                self.source
                            ),
                            12.,
                            p.muted,
                        )
                        .line_height(dp(16.)),
                    ),
            )
            .child(
                row()
                    .justify_between()
                    .gap(dp(8.))
                    .h(dp(26.))
                    .flex_shrink_0()
                    .child(
                        p.truncated(
                            l.t("selectionPolishPreview.resultLabel"),
                            12.,
                            FontWeight::SEMIBOLD,
                            p.ink,
                        )
                        .flex_1(),
                    )
                    .child(
                        row()
                            .gap(dp(2.))
                            .p(dp(2.))
                            .flex_shrink_0()
                            .rounded(radius::sm())
                            .bg(p.surface)
                            .border_1()
                            .border_color(p.line)
                            .child(Self::version_button(
                                p,
                                l,
                                "selection-undo-version",
                                "chevLeft",
                                "selectionPolishPreview.undoVersion",
                                can_undo,
                                false,
                                cx,
                            ))
                            .child(div().w(px(1.)).h(dp(12.)).bg(p.line).flex_shrink_0())
                            .child(Self::version_button(
                                p,
                                l,
                                "selection-redo-version",
                                "chevRight",
                                "selectionPolishPreview.redoVersion",
                                can_redo,
                                true,
                                cx,
                            )),
                    ),
            )
            .child(
                crate::access::input(
                    div().size_full().min_h_0().child(
                        Input::new(&self.input)
                            .size_full()
                            .rounded(radius::md())
                            .disabled(busy),
                    ),
                    &self.input,
                    l.t("selectionPolishPreview.resultLabel"),
                    false,
                    busy,
                )
                .min_h_0()
                .flex_1()
                .w_full(),
            )
            .child(
                row()
                    .w_full()
                    .gap(dp(8.))
                    .h(dp(34.))
                    .flex_shrink_0()
                    .child(
                        crate::access::input(
                            div().size_full().min_w_0().child(
                                Input::new(&self.instruction)
                                    .h(dp(34.))
                                    .rounded(radius::md())
                                    .disabled(busy),
                            ),
                            &self.instruction,
                            l.t("selectionPolishPreview.instructionLabel"),
                            false,
                            busy,
                        )
                        .flex_1()
                        .min_w_0()
                        .h_full(),
                    )
                    .child(
                        row()
                            .id("selection-send-instruction")
                            .named(send_name.clone())
                            .size(dp(34.))
                            .flex_shrink_0()
                            .justify_center()
                            .rounded(radius::md())
                            .border_1()
                            .when_else(
                                send_active,
                                |d| {
                                    d.bg(p.accent())
                                        .border_color(p.accent())
                                        .cursor_pointer()
                                        .hover(|s| s.opacity(0.88))
                                        .active(|s| s.opacity(0.72))
                                        .on_press(cx.listener(|s, _, w, cx| s.revise(w, cx)))
                                },
                                |d| {
                                    d.bg(p.surface)
                                        .border_color(p.line)
                                        .when(revising, |d| {
                                            d.bg(p.accent().opacity(0.85))
                                                .border_color(p.accent().opacity(0.85))
                                        })
                                        .when(confirming, |d| d.opacity(0.5))
                                        .when(!busy, |d| {
                                            d.cursor_pointer()
                                                .hover(move |s| s.bg(p.hover))
                                                .on_press(
                                                    cx.listener(|s, _, w, cx| s.revise(w, cx)),
                                                )
                                        })
                                        .when(busy, |d| d.cursor_default())
                                },
                            )
                            .child(if revising {
                                if crate::capsule::reduced_motion() {
                                    icon("refresh", 14., white()).into_any_element()
                                } else {
                                    Spinner::new()
                                        .with_size(Size::XSmall)
                                        .color(white())
                                        .into_any_element()
                                }
                            } else {
                                icon("send", 14., if send_active { white() } else { p.muted })
                                    .into_any_element()
                            })
                            .hover_label(send_name),
                    ),
            )
            .child(
                col()
                    .w_full()
                    .flex_shrink_0()
                    .child(crate::motion::Disclosure {
                        id: "selection-draft-error".into(),
                        body: self.error.clone().map(|text| {
                            div().child(
                                div()
                                    .id("selection-draft-error-scroll")
                                    .max_h(dp(40.))
                                    .overflow_y_scroll()
                                    .pb(dp(6.))
                                    .child(crate::access::status_text(
                                        paragraph(text.clone(), 12., p.red).line_height(dp(16.)),
                                        &text,
                                        true,
                                    )),
                            )
                        }),
                    })
                    .child(
                        row()
                            .justify_end()
                            .gap(dp(8.))
                            .flex_shrink_0()
                            .child(
                                p.button("cancel", l.t("selectionPolishPreview.cancel"))
                                    .h(dp(32.))
                                    .when_else(
                                        can_close,
                                        |d| d.on_press(cx.listener(|_, _, w, _| w.remove_window())),
                                        |d| d.opacity(0.5).cursor_default(),
                                    ),
                            )
                            .child({
                                let settled = l.t("selectionPolishPreview.confirmReplace");
                                let name = l.t(if confirming {
                                    "common.loading"
                                } else {
                                    "selectionPolishPreview.confirmReplace"
                                });
                                p.morph(
                                    "selection-apply-morph",
                                    p.solid("apply", p.ink).named(name).when_else(
                                        busy,
                                        |d| d.opacity(0.6).cursor_default(),
                                        |d| d.on_press(cx.listener(|s, _, w, cx| s.confirm(w, cx))),
                                    ),
                                    settled,
                                    p.bg,
                                )
                                .height(32.)
                                .pad_x(16.)
                                .busy(confirming)
                            }),
                    ),
            );
        crate::access::root(body, self.id.to_string())
    }
}
