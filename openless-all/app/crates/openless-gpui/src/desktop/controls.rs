use gpui::{
    ClickEvent, Context, Div, ElementId, FontWeight, Hsla, SharedString, Stateful, Window, div,
    prelude::*, px, rgb, rgba,
};
use gpui_component::input::{Input, InputState};
use openless_core::{ChannelKind, DictationPhase};

use super::{Desktop, Page};

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub surface: Hsla,
    pub card: Hsla,
    pub secondary: Hsla,
    pub faint: Hsla,
    pub inactive: Hsla,
    pub bar: Hsla,
    pub heat: [u32; 5],
    pub ink: Hsla,
    pub subtle: Hsla,
    pub line: Hsla,
    pub muted: Hsla,
    pub sidebar: Hsla,
    pub active: Hsla,
    pub accent: Hsla,
}

impl Palette {
    pub fn light() -> Self {
        Self {
            surface: rgb(0xffffff).into(),
            card: rgb(0xf9f9fa).into(),
            secondary: rgb(0x3f3f46).into(),
            faint: rgb(0x71717a).into(),
            inactive: rgb(0x71717a).into(),
            bar: rgb(0xa1a1aa).into(),
            heat: [0xe9e9eb, 0xc5dafa, 0x91baff, 0x5995ef, 0x2563eb],
            ink: rgb(0x09090b).into(),
            subtle: rgb(0x52525b).into(),
            line: rgb(0xe4e4e7).into(),
            muted: rgb(0xf4f4f5).into(),
            sidebar: rgb(0xf0f0f1).into(),
            active: rgb(0xdededf).into(),
            accent: rgb(0x2563eb).into(),
        }
    }

    pub fn dark() -> Self {
        Self {
            surface: rgb(0x1c1c1f).into(),
            card: rgb(0x232325).into(),
            secondary: rgb(0xd4d4d8).into(),
            faint: rgb(0x71717a).into(),
            inactive: rgb(0x7d7d86).into(),
            bar: rgb(0x65656c).into(),
            heat: [0x343436, 0x384a6b, 0x395d99, 0x396fc7, 0x3b82f6],
            ink: rgb(0xfafafa).into(),
            subtle: rgb(0xa1a1aa).into(),
            line: rgb(0x27272a).into(),
            muted: rgb(0x27272a).into(),
            sidebar: rgb(0x141417).into(),
            active: rgb(0x2c2c2e).into(),
            accent: rgb(0x74b7ff).into(),
        }
    }
}

#[derive(Clone)]
pub(super) enum Dialog {
    Selection(openless_core::SessionId, String),
    Delete(Page, String),
    ClearHistory,
    EditRecord(openless_core::DictationSession),
    DeleteImage(String, u32, String),
    Learn,
    Dictionary(super::vocabulary::Editor),
    EditStyle(String),
    Channel(ChannelKind, String),
}

impl Desktop {
    pub(super) fn row(&self) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(8. * self.scale()))
            .min_w_0()
    }

    pub(super) fn card(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .p(px(16. * self.scale()))
            .gap(px(12. * self.scale()))
            .bg(self.colors.card)
            .rounded(px(24. * self.scale()))
    }

    pub(super) fn label(&self, text: impl Into<SharedString>) -> Div {
        div()
            .text_size(px(12. * self.scale()))
            .text_color(self.colors.subtle)
            .child(text.into())
    }

    pub(super) fn button(
        &self,
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let colors = self.colors;
        self.row()
            .id(id)
            .tab_stop(true)
            .justify_center()
            .flex_shrink_0()
            .rounded(px(9. * self.scale()))
            .px(px(12. * self.scale()))
            .py(px(4. * self.scale()))
            .min_h(px(30. * self.scale()))
            .cursor_pointer()
            .text_size(px(13. * self.scale()))
            .font_weight(FontWeight::MEDIUM)
            .hover(move |style| style.bg(colors.active).text_color(colors.ink))
            .active(move |style| style.bg(colors.line).text_color(colors.ink))
            .focus(move |style| style.bg(colors.active).text_color(colors.accent))
            .child(text.into())
            .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                cx.stop_propagation();
                action(view, window, cx);
            }))
    }

    pub(super) fn link(
        &self,
        id: &'static str,
        label: &str,
        page: Page,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.button(id, self.t(label), cx, move |view, window, cx| {
            view.navigate(page, window, cx)
        })
    }

    pub(super) fn icon_button(
        &self,
        id: impl Into<ElementId>,
        icon: &'static str,
        hint: String,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let colors = self.colors;
        let scale = self.scale();
        self.row()
            .id(id)
            .tab_stop(true)
            .justify_center()
            .flex_shrink_0()
            .size(px(28. * scale))
            .rounded(px(8. * scale))
            .cursor_pointer()
            .text_color(colors.subtle)
            .hover(move |s| s.bg(colors.active).text_color(colors.ink))
            .active(move |s| s.bg(colors.line))
            .focus(move |s| s.text_color(colors.accent))
            .child(crate::assets::icon(icon).size(px(15. * scale)))
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(hint.clone()).build(window, cx)
            })
            .on_click(cx.listener(move |view, _, window, cx| {
                cx.stop_propagation();
                action(view, window, cx);
            }))
    }

    fn nav(
        &self,
        key: &'static str,
        page: Page,
        icon: &'static str,
        compact: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let scale = self.scale();
        let active = self.page == page;
        let colors = self.colors;
        self.row()
            .id(key)
            .tab_stop(true)
            .px(px(10. * scale))
            .h(px(33. * scale))
            .flex_shrink_0()
            .gap(px(10. * scale))
            .text_size(px(15. * scale))
            .text_color(colors.inactive)
            .rounded(px(6. * scale))
            .when(compact, |row| row.justify_center())
            .when(active, |row| {
                row.bg(colors.active)
                    .text_color(colors.ink)
                    .font_weight(FontWeight::MEDIUM)
            })
            .cursor_pointer()
            .hover(move |row| row.bg(colors.active).text_color(colors.ink))
            .child(crate::assets::icon(icon).size(px(16. * scale)))
            .when(!compact, |row| row.child(self.t(key)))
            .on_click(cx.listener(move |view, _, window, cx| view.navigate(page, window, cx)))
    }

    pub(super) fn sidebar(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let scale = self.scale();
        let compact = window.viewport_size().width < px(800. * scale);
        let mut side = div()
            .id("navigation")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(scale * if compact { 60. } else { 226. }))
            .h_full()
            .px(px(10. * scale))
            .pt(px(if cfg!(target_os = "macos") {
                38. * scale
            } else {
                18. * scale
            }))
            .pb(px(10. * scale))
            .gap(px(scale))
            .bg(self.colors.sidebar)
            .border_r_1()
            .border_color(self.colors.line)
            .overflow_y_scroll()
            .child(
                self.row()
                    .px(px(10. * scale))
                    .h(px(29. * scale))
                    .flex_shrink_0()
                    .mb(px(5. * scale))
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(15. * scale))
                    .child(if compact { "O" } else { "OpenLess" })
                    .when(
                        !compact && env!("CARGO_PKG_VERSION").contains("Beta"),
                        |row| {
                            row.child(
                                self.label("BETA")
                                    .text_size(px(10. * scale))
                                    .line_height(px(16. * scale))
                                    .font_weight(FontWeight::MEDIUM)
                                    .px(px(6. * scale))
                                    .bg(self.colors.accent.opacity(0.15))
                                    .rounded_md()
                                    .border_1()
                                    .border_color(self.colors.accent.opacity(0.3))
                                    .text_color(self.colors.accent),
                            )
                        },
                    ),
            )
            .child(self.nav("nav.overview", Page::Overview, "overview", compact, cx))
            .child(self.nav("nav.history", Page::History, "history", compact, cx))
            .child(self.nav("nav.vocab", Page::Vocabulary, "vocab", compact, cx));
        for (key, expanded, icon, styles) in [
            ("nav.group.style", self.expanded_style, "style", true),
            (
                "nav.group.tools",
                self.expanded_tools,
                "selectionAsk",
                false,
            ),
        ] {
            let colors = self.colors;
            side = side.child(
                self.row()
                    .id(key)
                    .tab_stop(true)
                    .px(px(10. * scale))
                    .h(px(33. * scale))
                    .flex_shrink_0()
                    .gap(px(10. * scale))
                    .text_color(colors.inactive)
                    .text_size(px(15. * scale))
                    .rounded(px(6. * scale))
                    .cursor_pointer()
                    .hover(move |row| row.bg(colors.active).text_color(colors.ink))
                    .child(crate::assets::icon(icon).size(px(16. * scale)))
                    .when(!compact, |row| {
                        row.child(div().flex_1().child(self.t(key))).child(
                            crate::assets::icon(if expanded { "chevDown" } else { "chevRight" })
                                .size(px(12. * scale)),
                        )
                    })
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if styles {
                            view.expanded_style ^= true
                        } else {
                            view.expanded_tools ^= true
                        }
                        cx.notify();
                    })),
            );
            if expanded {
                let pages = if styles {
                    vec![
                        ("nav.polishMode", Page::Styles, "style"),
                        ("nav.marketplace", Page::Marketplace, "archive"),
                        ("appStyles.title", Page::AppStyles, "layout"),
                    ]
                } else {
                    vec![
                        ("nav.selectionAsk", Page::Ask, "selectionAsk"),
                        ("nav.corrections", Page::Corrections, "check"),
                        ("nav.translation", Page::Translation, "translate"),
                        ("nav.quickNote", Page::QuickNote, "text"),
                    ]
                };
                let mut group = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .when(!compact, |group| group.pl_3());
                for (label, target, icon) in pages {
                    group = group.child(self.nav(label, target, icon, compact, cx));
                }
                side = side.child(group);
            }
        }
        side.child(div().flex_1()).child(
            self.row()
                .justify_between()
                .when(compact, |row| row.flex_col())
                .child(self.nav("settings.title", Page::Settings, "settings", compact, cx))
                .child(self.nav("shell.footer.usage", Page::Usage, "overview", compact, cx)),
        )
    }

    pub(super) fn header(&self, cx: &Context<Self>) -> Div {
        let scale = self.scale();
        let mut header = self.row().h(px(32.5 * scale)).flex_shrink_0().child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(25. * scale))
                .line_height(px(32.5 * scale))
                .font_weight(FontWeight::SEMIBOLD)
                .when_some(self.font_family("title"), |title, family| {
                    title.font_family(family)
                })
                .child(self.t(self.page.title())),
        );
        match self.page {
            Page::Overview => {
                let omni = self.data.credentials.as_ref().is_some_and(|status| {
                    status.pipeline_mode == openless_core::shared_types::PipelineMode::Multimodal
                });
                let mut providers = vec![
                    (
                        "asr",
                        "mic",
                        "overview.serviceHint.asr",
                        self.data.credentials.as_ref().map(|s| s.asr_configured),
                    ),
                    (
                        "llm",
                        "text",
                        "overview.serviceHint.llm",
                        self.data.credentials.as_ref().map(|s| s.llm_configured),
                    ),
                ];
                if omni {
                    providers = vec![(
                        "omni",
                        "mic",
                        "overview.serviceHint.omni",
                        self.data.credentials.as_ref().map(|s| s.omni_configured),
                    )];
                }
                for (id, icon, key, configured) in providers {
                    let color = match configured {
                        Some(true) => rgb(0x4ade80).into(),
                        Some(false) => rgb(0xf59e0b).into(),
                        None => self.colors.subtle,
                    };
                    header = header.child(
                        self.icon_button(id, icon, self.t(key), cx, move |view, window, cx| {
                            view.navigate(Page::Services, window, cx);
                            view.detail = Some(id);
                        })
                        .relative()
                        .size(px(32. * scale))
                        .text_color(color)
                        .child(
                            div()
                                .absolute()
                                .top(px(5. * scale))
                                .right(px(5. * scale))
                                .size(px(7. * scale))
                                .rounded_full()
                                .bg(color),
                        ),
                    );
                }
            }
            Page::History
                if self
                    .data
                    .history
                    .iter()
                    .any(|e| e.source != openless_core::HistorySource::QuickNote) =>
            {
                header = header.child(
                    self.button(
                        "clear-history",
                        self.t("common.clear"),
                        cx,
                        |view, window, cx| {
                            view.present(Dialog::ClearHistory, window, cx);
                        },
                    )
                    .text_color(self.colors.subtle)
                    .child(crate::assets::icon("trash").size(px(14. * scale))),
                );
            }
            Page::QuickNote => header = header.child(self.record_button(true, cx)),
            Page::Vocabulary => header = header.child(self.group_header(cx)),
            _ => {}
        }
        header
    }

    pub(super) fn record_button(&self, note: bool, cx: &Context<Self>) -> Stateful<Div> {
        let recording = matches!(
            self.backend.snapshot().dictation.phase,
            DictationPhase::Recording
        );
        let text = self.t(if recording {
            "qa.micStop"
        } else {
            "qa.mobileRecordStart"
        });
        self.button("record", text, cx, move |view, _, _| view.record(note))
            .bg(self.colors.ink)
            .text_color(self.colors.surface)
    }

    pub(super) fn present(&mut self, dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.open_dialog(dialog, window, cx);
    }

    pub(super) fn open_dialog(
        &mut self,
        dialog: Dialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> tokio::sync::oneshot::Receiver<bool> {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        if self.pending || self.dialog.is_some() {
            let _ = sender.send(false);
            if let Dialog::Selection(id, _) = dialog {
                let backend = self.backend.clone();
                tokio::spawn(async move {
                    let _ = backend.services().selection.cancel(Some(id)).await;
                });
            }
            return receiver;
        }
        self.notice = None;
        self.dialog_focus = window.focused(cx);
        self.dialog_result = Some(sender);
        if let Dialog::Channel(kind, id) = &dialog {
            self.channel = Some(super::channel::Editor::new(self, *kind, id, window, cx));
        }
        let initial = match &dialog {
            Dialog::Selection(_, text) => Some(text.clone()),
            Dialog::EditRecord(entry) => Some(entry.final_text.clone()),
            Dialog::Learn => self
                .records
                .learning
                .as_ref()
                .map(|state| state.original.clone()),
            Dialog::Dictionary(editor) => self.prepare_dictionary(editor, window, cx),
            Dialog::EditStyle(id) => self
                .data
                .packs
                .iter()
                .find(|pack| pack.id == *id)
                .map(|pack| pack.prompt.clone()),
            _ => None,
        };
        let multiline = matches!(
            dialog,
            Dialog::EditStyle(_) | Dialog::Selection(..) | Dialog::Learn | Dialog::EditRecord(_)
        ) || matches!(&dialog, Dialog::Dictionary(editor) if editor.multiline());
        let secret = matches!(dialog, Dialog::Channel(..));
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .multi_line(multiline)
                .masked(secret)
        });
        if let Some(value) = initial {
            field.update(cx, |state, cx| state.set_value(value, window, cx));
        }
        if !matches!(
            dialog,
            Dialog::Delete(..) | Dialog::ClearHistory | Dialog::DeleteImage(..)
        ) && !matches!(&dialog, Dialog::Dictionary(editor) if editor.deleting())
        {
            field.update(cx, |state, cx| state.focus(window, cx));
        }
        self.dialog_events = Some(cx.subscribe_in(
            &field,
            window,
            move |view, _, event, window, cx| match event {
                gpui_component::input::InputEvent::Change => cx.notify(),
                gpui_component::input::InputEvent::PressEnter { secondary }
                    if !multiline || *secondary =>
                {
                    if view.dialog.is_some() {
                        view.confirm(window, cx);
                    }
                }
                _ => {}
            },
        ));
        self.dialog = Some(dialog);
        self.dialog_field = Some(field);
        cx.notify();
        receiver
    }

    pub(super) fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Dialog::Selection(id, _)) = self.dialog.as_ref() {
            let backend = self.backend.clone();
            let id = *id;
            tokio::spawn(async move {
                let _ = backend.services().selection.cancel(Some(id)).await;
            });
        }
        self.resolve_dialog(false, window, cx);
    }

    pub(super) fn resolve_dialog(
        &mut self,
        confirmed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(state) = self.records.learning.take() {
            self.backend.cancel_history_learning(&state.token);
        }
        self.vocab.finish_editor();
        self.dialog_events = None;
        self.channel = None;
        self.dialog = None;
        self.dialog_field = None;
        window.focus(self.dialog_focus.take().as_ref().unwrap_or(&self.focus));
        if let Some(sender) = self.dialog_result.take() {
            let _ = sender.send(confirmed);
        }
        cx.notify();
    }

    pub(super) fn render_dialog(&self, cx: &Context<Self>) -> Stateful<Div> {
        let dialog = self.dialog.as_ref().unwrap();
        let title = self.t(match dialog {
            Dialog::Selection(..) => "qa.editApplyReplace",
            Dialog::Delete(..) => "common.delete",
            Dialog::ClearHistory => "common.clear",
            Dialog::DeleteImage(..) => "history.deleteCopiedImage",
            Dialog::Learn => "historyLearning.title",
            Dialog::EditRecord(_) => "vocab.edit",
            Dialog::Dictionary(editor) => editor.title(),
            Dialog::EditStyle(_) => "style.customPromptTitle",
            Dialog::Channel(_, id) if id.is_empty() => "settings.channels.add",
            Dialog::Channel(..) => "settings.channels.edit",
        });
        let mut panel = self
            .card()
            .w_full()
            .min_w_0()
            .overflow_x_hidden()
            .p_6()
            .shadow_lg()
            .gap_4()
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            );
        match dialog {
            Dialog::Delete(page, id) => {
                let summary = self.item_label(*page, id);
                panel = panel.child(div().truncate().child(summary));
            }
            Dialog::ClearHistory => {
                let count = self
                    .data
                    .history
                    .iter()
                    .filter(|e| e.source != openless_core::HistorySource::QuickNote)
                    .count();
                panel = panel.child(
                    self.t("history.confirmClear")
                        .replace("{{count}}", &count.to_string()),
                );
            }
            Dialog::DeleteImage(_, _, label) => {
                panel = panel.child(
                    self.t("history.confirmDeleteCopiedImage")
                        .replace("{{label}}", label),
                )
            }
            Dialog::Learn => panel = self.learning_panel(panel, cx),
            Dialog::EditRecord(_) => {
                panel = panel.child(
                    Input::new(self.dialog_field.as_ref().unwrap()).h(px(200. * self.scale())),
                )
            }
            Dialog::Dictionary(editor) => panel = self.dictionary_panel(editor, panel, cx),
            Dialog::Channel(..) => panel = self.channel.as_ref().unwrap().render(panel, self, cx),
            _ => panel = panel.child(Input::new(self.dialog_field.as_ref().unwrap())),
        }
        if let Some(error) = &self.notice {
            panel = panel.child(self.label(error.clone()));
        }
        let cancel = self.t("common.cancel");
        let confirm = self.t(match dialog {
            Dialog::ClearHistory | Dialog::Delete(..) | Dialog::DeleteImage(..) => "common.delete",
            Dialog::Dictionary(editor) if editor.deleting() => "common.delete",
            Dialog::Dictionary(super::vocabulary::Editor::Import(_)) => "vocabGroups.confirmImport",
            Dialog::Dictionary(_) | Dialog::EditRecord(_) => "vocab.editSave",
            Dialog::Learn
                if self
                    .records
                    .learning
                    .as_ref()
                    .is_some_and(|state| state.candidates.is_none()) =>
            {
                "historyLearning.review"
            }
            _ => "common.confirmAction",
        });
        panel = panel.child(
            self.row()
                .justify_end()
                .child(self.button("cancel", cancel, cx, |view, window, cx| {
                    view.dismiss(window, cx)
                }))
                .child(
                    self.button("confirm", confirm, cx, |view, window, cx| {
                        view.confirm(window, cx)
                    })
                    .bg(self.colors.ink)
                    .text_color(self.colors.surface),
                ),
        );
        div()
            .id("dialog")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(0x00000055))
            .child(
                div()
                    .id("modal-scroll")
                    .w(px(480. * self.scale()))
                    .max_h(gpui::relative(0.9))
                    .max_w(gpui::relative(0.96))
                    .overflow_y_scroll()
                    .child(panel),
            )
    }
}
