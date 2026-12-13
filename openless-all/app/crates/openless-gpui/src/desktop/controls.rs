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
            ink: rgb(0xfafafa).into(),
            subtle: rgb(0xa1a1aa).into(),
            line: rgb(0x27272a).into(),
            muted: rgb(0x27272a).into(),
            sidebar: rgb(0x18181b).into(),
            active: rgb(0x3f3f46).into(),
            accent: rgb(0x60a5fa).into(),
        }
    }
}

#[derive(Clone)]
pub(super) enum Dialog {
    Selection(openless_core::SessionId, String),
    Delete(Page, String),
    EditWord(String),
    EditStyle(String),
    Channel(ChannelKind, String),
}

impl Desktop {
    pub(super) fn row(&self) -> Div {
        div().flex().items_center().gap_2().min_w_0()
    }

    pub(super) fn card(&self) -> Div {
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .p_4()
            .gap_3()
            .border_1()
            .border_color(self.colors.line)
            .bg(self.colors.surface)
            .rounded(px(16.))
    }

    pub(super) fn label(&self, text: impl Into<SharedString>) -> Div {
        div()
            .text_size(px(12.))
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
            .rounded(px(9.))
            .px_3()
            .py_1()
            .min_h(px(30.))
            .cursor_pointer()
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .hover(move |style| style.bg(colors.active))
            .active(move |style| style.bg(colors.line))
            .focus(move |style| style.border_1().border_color(colors.accent))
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

    fn nav(
        &self,
        key: &'static str,
        page: Page,
        icon: &'static str,
        compact: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let active = self.page == page;
        let colors = self.colors;
        self.row()
            .id(key)
            .tab_stop(true)
            .px_3()
            .h(px(36.))
            .rounded(px(10.))
            .when(compact, |row| row.justify_center())
            .when(active, |row| {
                row.bg(colors.active).font_weight(FontWeight::SEMIBOLD)
            })
            .cursor_pointer()
            .hover(move |row| row.bg(colors.active))
            .child(crate::assets::icon(icon))
            .when(!compact, |row| row.child(self.t(key)))
            .on_click(cx.listener(move |view, _, window, cx| view.navigate(page, window, cx)))
    }

    pub(super) fn sidebar(&self, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let compact = window.viewport_size().width < px(800.);
        let mut side = div()
            .id("navigation")
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(if compact { 66. } else { 248. }))
            .h_full()
            .px(px(12.))
            .py(px(18.))
            .gap_1()
            .bg(self.colors.sidebar)
            .border_r_1()
            .border_color(self.colors.line)
            .overflow_y_scroll()
            .child(
                self.row()
                    .px_3()
                    .mb_4()
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(18.))
                    .child(if compact { "O" } else { "OpenLess" })
                    .when(
                        !compact && env!("CARGO_PKG_VERSION").contains("Beta"),
                        |row| {
                            row.child(
                                self.label("BETA")
                                    .text_size(px(10.))
                                    .px_2()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(self.colors.line)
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
                    .px_3()
                    .h(px(36.))
                    .rounded(px(10.))
                    .cursor_pointer()
                    .hover(move |row| row.bg(colors.active))
                    .child(crate::assets::icon(icon))
                    .when(!compact, |row| {
                        row.child(div().flex_1().child(self.t(key)))
                            .child(crate::assets::icon(if expanded {
                                "chevDown"
                            } else {
                                "chevRight"
                            }))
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
        let mut header = self.row().child(
            div()
                .flex_1()
                .text_size(px(28.))
                .font_weight(FontWeight::SEMIBOLD)
                .when_some(self.font_family("title"), |title, family| {
                    title.font_family(family)
                })
                .child(self.t(self.page.title())),
        );
        match self.page {
            Page::Overview => {
                if let Some(status) = &self.data.credentials {
                    for (id, label, configured) in [
                        ("asr", "overview.asrKind", status.asr_configured),
                        ("llm", "overview.llmKind", status.llm_configured),
                    ] {
                        header = header.child(
                            self.button(id, self.t(label), cx, |view, window, cx| {
                                view.navigate(Page::Services, window, cx);
                            })
                            .child(
                                div().size(px(7.)).rounded_full().bg(rgb(if configured {
                                    0x16a34a
                                } else {
                                    0xd97706
                                })),
                            ),
                        );
                    }
                }
            }
            _ => {
                header = header.child(self.button(
                    "refresh",
                    self.t("common.refresh"),
                    cx,
                    |view, _, cx| {
                        view.notice = None;
                        view.reload(cx);
                    },
                ))
            }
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
        self.dialog_focus = window.focused(cx);
        self.dialog_result = Some(sender);
        if let Dialog::Channel(_, id) = &dialog {
            self.channel = Some(super::channel::Editor::new(self, id, window, cx));
        }
        let initial = match &dialog {
            Dialog::Selection(_, text) => Some(text.clone()),
            Dialog::EditWord(id) => self
                .data
                .words
                .iter()
                .find(|word| word.id == *id)
                .map(|word| word.phrase.clone()),
            Dialog::EditStyle(id) => self
                .data
                .packs
                .iter()
                .find(|pack| pack.id == *id)
                .map(|pack| pack.prompt.clone()),
            _ => None,
        };
        let multiline = matches!(dialog, Dialog::EditStyle(_) | Dialog::Selection(..));
        let secret = matches!(dialog, Dialog::Channel(..));
        let field = cx.new(|cx| {
            InputState::new(window, cx)
                .multi_line(multiline)
                .masked(secret)
        });
        if let Some(value) = initial {
            field.update(cx, |state, cx| state.set_value(value, window, cx));
        }
        if !matches!(dialog, Dialog::Delete(..)) {
            field.update(cx, |state, cx| state.focus(window, cx));
        }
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
            Dialog::EditWord(_) => "vocab.editTitle",
            Dialog::EditStyle(_) => "style.customPromptTitle",
            Dialog::Channel(_, id) if id.is_empty() => "settings.channels.add",
            Dialog::Channel(..) => "settings.channels.edit",
        });
        let mut panel = self.card().w(px(440.)).p_6().shadow_lg().gap_4().child(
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
            Dialog::Channel(..) => panel = self.channel.as_ref().unwrap().render(panel, self),
            _ => panel = panel.child(Input::new(self.dialog_field.as_ref().unwrap())),
        }
        if let Some(error) = &self.notice {
            panel = panel.child(self.label(error.clone()));
        }
        let cancel = self.t("common.cancel");
        let confirm = self.t("common.confirmAction");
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
            .child(panel)
    }
}
