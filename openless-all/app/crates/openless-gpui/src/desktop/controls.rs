use gpui::{
    Animation, AnimationExt, AnyElement, Context, Div, ElementId, FontWeight,
    SharedString, Stateful, Window, div, prelude::*, px,
};
use gpui_component::input::InputState;
use openless_core::{DictationPhase, ProviderKind};

use super::components::{ButtonSize, ButtonVariant, PageHeaderSpec};
use super::theme::{RADIUS_CARD, RADIUS_DIALOG, RADIUS_SIDEBAR_ITEM};
use super::{Desktop, Page};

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
    Channel(ProviderKind, String),
}

impl Desktop {
    pub(super) fn t_opt(&self, key: &str) -> Option<String> {
        let text = self.t(key);
        if text == key || text.trim().is_empty() {
            None
        } else {
            Some(text)
        }
    }

    pub(super) fn row(&self) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(8. * self.scale()))
            .min_w_0()
    }

    pub(super) fn card(&self) -> Div {
        let s = self.scale();
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .p(px(16. * s))
            .gap(px(12. * s))
            .bg(self.colors.surface_raised)
            .rounded(px(RADIUS_CARD * s))
    }

    pub(super) fn label(&self, text: impl Into<SharedString>) -> Div {
        div()
            .text_size(px(13.5 * self.scale()))
            .text_color(self.colors.ink_3)
            .child(text.into())
    }

    pub(super) fn button(
        &self,
        id: impl Into<ElementId>,
        text: impl Into<SharedString>,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        self.ol_button(id, text, ButtonVariant::Ghost, ButtonSize::Sm, cx, action)
    }

    pub(super) fn link(
        &self,
        id: &'static str,
        label: &str,
        page: Page,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.ol_button(
            id,
            self.t(label),
            ButtonVariant::Ghost,
            ButtonSize::Sm,
            cx,
            move |view, window, cx| view.navigate(page, window, cx),
        )
    }

    pub(super) fn icon_button(
        &self,
        id: impl Into<ElementId>,
        icon: &'static str,
        hint: String,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        self.ol_icon_button(
            id,
            icon,
            hint,
            ButtonVariant::Ghost,
            ButtonSize::Sm,
            cx,
            action,
        )
    }

    fn nav_item(
        &self,
        key: &'static str,
        page: Page,
        icon: Option<&'static str>,
        subitem: bool,
        compact: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let s = self.scale();
        let active = self.page == page;
        let c = self.colors;
        let mut row = div()
            .id(key)
            .tab_index(0)
            .flex()
            .items_center()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .gap(px(10. * s))
            .py(px(if subitem { 5.5 } else { 6.5 } * s))
            .pr(px(10. * s))
            .pl(px(if subitem && !compact { 30. } else { 10. } * s))
            .rounded(px(RADIUS_SIDEBAR_ITEM * s))
            .text_size(px(if subitem { 15. } else { 16. } * s))
            .line_height(px(if subitem { 20. } else { 21. } * s))
            .cursor_pointer()
            .when(compact, |r| r.justify_center().px(px(8. * s)))
            .when(active, |r| {
                r.bg(c.sidebar_active)
                    .text_color(c.ink)
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(!active, |r| {
                r.text_color(c.inactive)
                    .font_weight(FontWeight::MEDIUM)
                    .hover(move |st| st.bg(c.sidebar_hover).text_color(c.choice_hover_ink))
            });
        if let Some(icon_name) = icon.filter(|_| !subitem || compact) {
            row = row.child(
                crate::assets::icon(icon_name)
                    .size(px(16. * s))
                    .flex_shrink_0(),
            );
        }
        if !compact {
            row = row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .child(self.t(key)),
            );
        }
        row.on_click(cx.listener(move |view, _, window, cx| view.navigate(page, window, cx)))
    }

    fn footer_nav_item(
        &self,
        id: &'static str,
        label_key: &'static str,
        page: Page,
        icon: &'static str,
        active: bool,
        compact: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let s = self.scale();
        let c = self.colors;
        div()
            .id(id)
            .tab_index(0)
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .gap(px(8. * s))
            .px(px(if compact { 8. } else { 12. } * s))
            .py(px(6.5 * s))
            .rounded(px(RADIUS_SIDEBAR_ITEM * s))
            .text_size(px(15.5 * s))
            .line_height(px(20. * s))
            .whitespace_nowrap()
            .cursor_pointer()
            .when(active, |r| {
                r.bg(c.sidebar_active)
                    .text_color(c.ink)
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(!active, |r| {
                r.text_color(c.inactive)
                    .font_weight(FontWeight::MEDIUM)
                    .hover(move |st| st.bg(c.sidebar_hover).text_color(c.choice_hover_ink))
            })
            .child(crate::assets::icon(icon).size(px(16. * s)).flex_shrink_0())
            .when(!compact, |r| r.child(self.t(label_key)))
            .on_click(cx.listener(move |view, _, window, cx| view.navigate(page, window, cx)))
    }

    /// 1:1 translation of `DesktopSidebar.tsx` + `shell-navigation.css`:
    /// Pinned clickable Brand at top, independently scrollable nav in middle,
    /// pinned 2-column footer (Settings / Usage) at bottom.
    pub(super) fn sidebar(&self, window: &Window, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let compact = window.viewport_size().width < px(720. * s);
        let style_children: [(&'static str, Page, &'static str); 3] = [
            ("nav.polishMode", Page::Styles, "style"),
            ("nav.marketplace", Page::Marketplace, "archive"),
            ("appStyles.title", Page::AppStyles, "layout"),
        ];
        let tool_children: [(&'static str, Page, &'static str); 4] = [
            ("nav.selectionAsk", Page::Ask, "selectionAsk"),
            ("nav.corrections", Page::Corrections, "check"),
            ("nav.translation", Page::Translation, "translate"),
            ("nav.quickNote", Page::QuickNote, "text"),
        ];

        let brand = div()
            .id("sidebar-brand")
            .tab_index(0)
            .flex()
            .items_center()
            .gap(px(8. * s))
            .flex_shrink_0()
            .w_full()
            .px(px(10. * s))
            .pb(px(10. * s))
            .cursor_pointer()
            .when(compact, |r| r.justify_center().px_0())
            .child(
                div()
                    .text_size(px(16.5 * s))
                    .font_weight(FontWeight::BOLD)
                    .text_color(c.ink)
                    .child(if compact { "O" } else { "OpenLess" }),
            )
            .when(
                !compact && env!("CARGO_PKG_VERSION").contains("Beta"),
                |row| {
                    row.child(
                        div()
                            .px(px(7. * s))
                            .py(px(1.5 * s))
                            .rounded_full()
                            .bg(c.blue_soft)
                            .border_1()
                            .border_color(c.pill_blue_border)
                            .text_size(px(10.5 * s))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c.blue)
                            .child(self.t_opt("shell.betaTag").unwrap_or_else(|| "BETA".into())),
                    )
                },
            )
            .on_click(cx.listener(|view, _, window, cx| {
                view.navigate(Page::Overview, window, cx);
            }));

        let mut nav = div()
            .id("navigation")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.nav_scroll)
            .flex()
            .flex_col()
            .gap(px(1. * s))
            .child(self.nav_item("nav.overview", Page::Overview, Some("overview"), false, compact, cx))
            .child(self.nav_item("nav.history", Page::History, Some("history"), false, compact, cx))
            .child(self.nav_item("nav.vocab", Page::Vocabulary, Some("vocab"), false, compact, cx));

        for (key, expanded, icon, is_style) in [
            ("nav.group.style", self.expanded_style, "style", true),
            ("nav.group.tools", self.expanded_tools, "selectionAsk", false),
        ] {
            let children: &[(&'static str, Page, &'static str)] = if is_style {
                &style_children
            } else {
                &tool_children
            };
            let contains_current = children.iter().any(|(_, page, _)| *page == self.page);
            let group_active = contains_current && !expanded;
            let group_header = div()
                .id(key)
                .tab_index(0)
                .flex()
                .items_center()
                .w_full()
                .flex_shrink_0()
                .gap(px(10. * s))
                .px(px(10. * s))
                .py(px(6.5 * s))
                .rounded(px(RADIUS_SIDEBAR_ITEM * s))
                .text_size(px(16. * s))
                .line_height(px(21. * s))
                .cursor_pointer()
                .when(compact, |r| r.justify_center().px(px(8. * s)))
                .when(group_active, |r| {
                    r.bg(c.sidebar_active)
                        .text_color(c.ink)
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!group_active, |r| {
                    r.text_color(c.inactive)
                        .font_weight(FontWeight::MEDIUM)
                        .hover(move |st| st.bg(c.sidebar_hover).text_color(c.choice_hover_ink))
                })
                .child(crate::assets::icon(icon).size(px(16. * s)).flex_shrink_0())
                .when(!compact, |row| {
                    row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(self.t(key)),
                    )
                        .child(
                            crate::assets::icon(if expanded { "chevDown" } else { "chevRight" })
                                .size(px(12. * s))
                                .flex_shrink_0(),
                        )
                })
                .on_click(cx.listener(move |view, _, _, cx| {
                    if is_style {
                        view.expanded_style ^= true;
                    } else {
                        view.expanded_tools ^= true;
                    }
                    cx.notify();
                }));

            nav = nav.child(group_header);
            if expanded {
                let mut sub = div()
                    .flex()
                    .flex_col()
                    .gap(px(1. * s))
                    .pt(px(1. * s))
                    .pb(px(2. * s));
                for &(label, target, sub_icon) in children {
                    sub = sub.child(self.nav_item(
                        label,
                        target,
                        Some(sub_icon),
                        true,
                        compact,
                        cx,
                    ));
                }
                nav = nav.child(sub.with_animation(
                    ElementId::Name(SharedString::from(format!("nav-sub:{key}"))),
                    Animation::new(std::time::Duration::from_millis(180))
                        .with_easing(gpui::ease_out_quint()),
                    move |el, t| {
                        el.opacity(0.35 + 0.65 * t)
                            .relative()
                            .top(px((1.0 - t) * -4.0 * s))
                    },
                ));
            }
        }

        let settings_active = matches!(
            self.page,
            Page::Settings | Page::Services | Page::Models | Page::Sync
        );
        let footer = div()
            .flex_shrink_0()
            .pt(px(8. * s))
            .flex()
            .when(compact, |f| f.flex_col().items_center().gap(px(4. * s)))
            .when(!compact, |f| {
                f.items_center().justify_between().gap(px(4. * s))
            })
            .child(self.footer_nav_item(
                "settings.title",
                "shell.footer.settings",
                Page::Settings,
                "settings",
                settings_active,
                compact,
                cx,
            ))
            .child(self.footer_nav_item(
                "shell.footer.usage",
                "shell.footer.usage",
                Page::Usage,
                "overview",
                self.page == Page::Usage,
                compact,
                cx,
            ));

        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(s * if compact { 60. } else { 226. }))
            .h_full()
            .px(px(10. * s))
            .pt(px(if cfg!(target_os = "macos") {
                44. * s
            } else {
                12. * s
            }))
            .pb(px(12. * s))
            .bg(c.sidebar)
            .border_r_1()
            .border_color(c.line)
            .child(brand)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(nav),
            )
            .child(footer)
    }

    pub(super) fn header(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let spec = match self.page {
            Page::Overview => PageHeaderSpec {
                kicker: None,
                title: self.t("overview.title"),
                desc: None,
                compact: true,
            },
            Page::History => PageHeaderSpec {
                kicker: self.t_opt("history.kicker"),
                title: self.t("history.title"),
                desc: self.t_opt("history.desc"),
                compact: false,
            },
            Page::QuickNote => PageHeaderSpec {
                kicker: self
                    .t_opt("quickNote.kicker")
                    .or_else(|| Some(self.t("quickNote.title"))),
                title: self.t("quickNote.title"),
                desc: self.t_opt("quickNote.desc"),
                compact: false,
            },
            Page::Vocabulary => PageHeaderSpec {
                kicker: self.t_opt("vocab.kicker"),
                title: self.t("vocab.title"),
                desc: self.t_opt("vocab.desc"),
                compact: false,
            },
            Page::Styles => PageHeaderSpec {
                kicker: self.t_opt("style.pack.kicker"),
                title: self.t("style.pack.title"),
                desc: self.t_opt("style.pack.desc"),
                compact: false,
            },
            Page::AppStyles => PageHeaderSpec {
                kicker: None,
                title: self.t("appStyles.title"),
                desc: None,
                compact: true,
            },
            Page::Marketplace => PageHeaderSpec {
                kicker: self.t_opt("marketplace.kicker"),
                title: self.t("marketplace.title"),
                desc: self.t_opt("marketplace.desc"),
                compact: false,
            },
            Page::Corrections => PageHeaderSpec {
                kicker: None,
                title: self.t("vocab.corrections.title"),
                desc: self.t_opt("vocab.corrections.tip"),
                compact: false,
            },
            Page::Translation => PageHeaderSpec {
                kicker: None,
                title: self.t("translation.title"),
                desc: self.t_opt("translation.desc"),
                compact: false,
            },
            Page::Usage => PageHeaderSpec {
                kicker: None,
                title: self.t("shell.footer.usage"),
                desc: self.t_opt("desktopUsage.description"),
                compact: false,
            },
            _ => PageHeaderSpec {
                kicker: None,
                title: self.t(self.page.title()),
                desc: None,
                compact: true,
            },
        };

        let right: Option<AnyElement> = match self.page {
            Page::Overview => {
                let mode = self
                    .data
                    .credentials
                    .as_ref()
                    .map(|status| status.pipeline_mode)
                    .unwrap_or(openless_core::shared_types::PipelineMode::Traditional);
                let providers = match mode {
                    openless_core::shared_types::PipelineMode::Multimodal => vec![(
                        "omni",
                        "mic",
                        "overview.serviceHint.omni",
                        self.data.credentials.as_ref().map(|st| st.omni_configured),
                    )],
                    openless_core::shared_types::PipelineMode::Deepseek => vec![(
                        "deepseek",
                        "sparkle",
                        "modal.serviceViews.deepseek",
                        self.data
                            .credentials
                            .as_ref()
                            .map(|st| st.asr_configured && st.llm_configured),
                    )],
                    openless_core::shared_types::PipelineMode::Traditional => vec![
                        (
                            "asr",
                            "mic",
                            "overview.serviceHint.asr",
                            self.data.credentials.as_ref().map(|st| st.asr_configured),
                        ),
                        (
                            "llm",
                            "text",
                            "overview.serviceHint.llm",
                            self.data.credentials.as_ref().map(|st| st.llm_configured),
                        ),
                    ],
                };
                let mut strip = self.row().gap(px(6. * s));
                for (id, icon, key, configured) in providers {
                    let color = match configured {
                        Some(true) => c.ok,
                        Some(false) => c.warn,
                        None => c.ink_3,
                    };
                    strip = strip.child(
                        self.ol_icon_button(
                            id,
                            icon,
                            self.t(key),
                            ButtonVariant::Ghost,
                            ButtonSize::Md,
                            cx,
                            move |view, window, cx| {
                                view.navigate(Page::Services, window, cx);
                                view.detail = Some(id);
                            },
                        )
                        .relative()
                        .size(px(32. * s))
                        .min_h(px(32. * s))
                        .text_color(color)
                        .child(
                            div()
                                .absolute()
                                .top(px(5. * s))
                                .right(px(5. * s))
                                .size(px(7. * s))
                                .rounded_full()
                                .bg(color),
                        ),
                    );
                }
                Some(strip.into_any_element())
            }
            Page::History
                if self
                    .data
                    .history
                    .iter()
                    .any(|e| e.source != openless_core::HistorySource::QuickNote) =>
            {
                Some(
                    self.ol_button_icon(
                        "clear-history",
                        "trash",
                        self.t("common.clear"),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        cx,
                        |view, window, cx| {
                            view.present(Dialog::ClearHistory, window, cx);
                        },
                    )
                    .text_color(c.ink_3)
                    .into_any_element(),
                )
            }
            Page::QuickNote => Some(self.record_button(true, cx).into_any_element()),
            Page::Vocabulary => Some(self.group_header(cx).into_any_element()),
            Page::Styles => Some(
                self.ol_button_icon(
                    "import-style",
                    "archive",
                    self.t("style.pack.importZip"),
                    ButtonVariant::Blue,
                    ButtonSize::Sm,
                    cx,
                    |view, _, cx| view.import_pack(cx),
                )
                .into_any_element(),
            ),
            Page::AppStyles => Some(self.app_styles_header_menu(cx)),
            Page::Marketplace => Some(self.marketplace_header_actions(cx)),
            _ => None,
        };

        self.page_header_view(spec, right)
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
        let variant = if recording {
            ButtonVariant::Danger
        } else {
            ButtonVariant::Primary
        };
        self.ol_button_icon(
            "record",
            "mic",
            text,
            variant,
            ButtonSize::Sm,
            cx,
            move |view, _, _| view.record(note),
        )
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
        self.switch_gen.clear();
        self.dialog_seq = self.dialog_seq.wrapping_add(1);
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
            Dialog::Delete(..) | Dialog::ClearHistory | Dialog::DeleteImage(..) | Dialog::Channel(..)
        ) && !matches!(&dialog, Dialog::Dictionary(editor) if editor.deleting())
        {
            field.update(cx, |state, cx| state.focus(window, cx));
        }
        self.dialog_events = Some(cx.subscribe_in(
            &field,
            window,
            move |view, _, event, window, cx| match event {
                gpui_component::input::InputEvent::Change
                | gpui_component::input::InputEvent::Focus
                | gpui_component::input::InputEvent::Blur => cx.notify(),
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
        self.dialog_scroll.set_offset(gpui::point(px(0.), px(0.)));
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
        self.switch_gen.clear();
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

    /// 1:1 translation of `StructuredDialog` (`dialog.css` + `overlays.css`).
    pub(super) fn render_dialog(&self, cx: &Context<Self>) -> Stateful<Div> {
        let s = self.scale();
        let c = self.colors;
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
        let destructive = matches!(
            dialog,
            Dialog::ClearHistory | Dialog::Delete(..) | Dialog::DeleteImage(..)
        ) || matches!(dialog, Dialog::Dictionary(editor) if editor.deleting());

        let header = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16. * s))
            .px(px(24. * s))
            .pt(px(22. * s))
            .pb(px(14. * s))
            .flex_shrink_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(18. * s))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.ink)
                    .child(title),
            )
            .child(self.ol_icon_button(
                "dialog-close",
                "close",
                self.t("common.cancel"),
                ButtonVariant::Ghost,
                ButtonSize::Sm,
                cx,
                |view, window, cx| view.dismiss(window, cx),
            ));

        let mut body = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(12. * s))
            .px(px(24. * s))
            .pb(px(18. * s))
            .text_size(px(15. * s))
            .text_color(c.ink_2);

        match dialog {
            Dialog::Delete(page, id) => {
                let summary = self.item_label(*page, id);
                body = body.child(div().text_color(c.ink_2).child(summary));
            }
            Dialog::ClearHistory => {
                let count = self
                    .data
                    .history
                    .iter()
                    .filter(|e| e.source != openless_core::HistorySource::QuickNote)
                    .count();
                body = body.child(
                    self.t("history.confirmClear")
                        .replace("{{count}}", &count.to_string()),
                );
            }
            Dialog::DeleteImage(_, _, label) => {
                body = body.child(
                    self.t("history.confirmDeleteCopiedImage")
                        .replace("{{label}}", label),
                );
            }
            Dialog::Learn => body = self.learning_panel(body, cx),
            Dialog::EditRecord(_) => {
                body = body.child(
                    self.text_field(self.dialog_field.as_ref().unwrap())
                        .multiline(200.),
                );
            }
            Dialog::Dictionary(editor) => body = self.dictionary_panel(editor, body, cx),
            Dialog::Channel(..) => body = self.channel.as_ref().unwrap().render(body, self, cx),
            Dialog::EditStyle(_) | Dialog::Selection(..) => {
                body = body.child(
                    self.text_field(self.dialog_field.as_ref().unwrap())
                        .multiline(140.),
                );
            }
        }

        let error_line = self.notice.clone().map(|error| {
            div()
                .px(px(24. * s))
                .pb(px(10. * s))
                .text_size(px(13. * s))
                .text_color(c.err)
                .child(error)
        });

        let cancel = self.t("common.cancel");
        let confirm = self.t(match dialog {
            Dialog::ClearHistory | Dialog::Delete(..) | Dialog::DeleteImage(..) => "common.delete",
            Dialog::Dictionary(editor) if editor.deleting() => "common.delete",
            Dialog::Dictionary(super::vocabulary::Editor::Import(_)) => "vocabGroups.confirmImport",
            Dialog::Dictionary(_) | Dialog::EditRecord(_) | Dialog::Channel(..) => "vocab.editSave",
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

        let confirm_variant = if destructive {
            ButtonVariant::Danger
        } else {
            ButtonVariant::Primary
        };

        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8. * s))
            .px(px(24. * s))
            .py(px(16. * s))
            .flex_shrink_0()
            .child(self.ol_button(
                "cancel",
                cancel,
                ButtonVariant::Secondary,
                ButtonSize::Sm,
                cx,
                |view, window, cx| view.dismiss(window, cx),
            ))
            .child(self.ol_button(
                "confirm",
                confirm,
                confirm_variant,
                ButtonSize::Sm,
                cx,
                |view, window, cx| view.confirm(window, cx),
            ));

        let card = div()
            .id("dialog-card")
            .w_full()
            .min_w_0()
            .max_h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(RADIUS_DIALOG * s))
            .bg(c.surface_raised)
            .border_1()
            .border_color(c.line)
            .shadow(c.shadow_dialog())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(header)
            .child(
                div()
                    .relative()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("modal-scroll")
                            .w_full()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .overflow_y_scroll()
                            .track_scroll(&self.dialog_scroll)
                            .child(body),
                    ),
            )
            .when_some(error_line, |panel, err| panel.child(err))
            .child(footer);

        let dialog_width = if matches!(dialog, Dialog::Channel(..)) {
            540.
        } else {
            500.
        };
        let container = div()
            .w(px(dialog_width * s))
            .max_w(gpui::relative(0.94))
            .max_h(gpui::relative(0.9))
            .flex()
            .flex_col()
            .child(card);

        let dialog_anim_id =
            ElementId::Name(SharedString::from(format!("dialog-enter:{}", self.dialog_seq)));
        div()
            .id("dialog")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(c.overlay_bg)
            .on_click(cx.listener(|view, _, window, cx| view.dismiss(window, cx)))
            .child(container.with_animation(
                dialog_anim_id,
                Animation::new(std::time::Duration::from_millis(240))
                    .with_easing(gpui::ease_out_quint()),
                move |el, progress| {
                    el.opacity(progress)
                        .relative()
                        .top(px((1.0 - progress) * 8.0 * s))
                },
            ))
    }
}
