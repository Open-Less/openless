use super::*;
use crate::ui::{space, type_size};
use gpui_component::input::Input as TextInput;

fn control(
    state: &Input,
    name: SharedString,
    index: usize,
    height: f32,
    corner: Rems,
    e: &Editor,
    p: Palette,
) -> Div {
    let busy = e.saving;
    let field = TextInput::new(state)
        .appearance(false)
        .disabled(busy)
        .tab_index(index as isize)
        .w_full()
        .h(dp(height))
        .min_h(dp(height))
        .border_1()
        .border_color(if e.focused == Some(state.entity_id()) {
            p.blue
        } else {
            transparent_black()
        })
        .rounded(corner)
        .text_size(dp(13.))
        .line_height(dp(21.))
        .px(dp(12.))
        .bg(if height > 36. { p.bg } else { p.surface })
        .when(height > 36., |d| d.py(dp(12.)))
        .text_color(p.ink);
    let mut container = div().w_full().min_w_0().child(field);
    if e.reveal.get() == Some(state.entity_id()) {
        e.reveal.set(None);
        let scroll = e.scroll.clone();
        container = container.on_children_prepainted(move |bounds, w, cx| {
            let Some(field) = bounds.first().copied() else {
                return;
            };
            let scroll = scroll.clone();
            w.defer(cx, move |w, _| {
                let viewport = scroll.bounds();
                let top = viewport.top() + w.rem_size() * 1.75;
                let bottom = viewport.bottom() - w.rem_size() * 1.75;
                let shift = if field.top() < top || field.size.height > bottom - top {
                    field.top() - top
                } else {
                    (field.bottom() - bottom).max(px(0.))
                };
                if shift.abs() > px(1.) {
                    let mut offset = scroll.offset();
                    offset.y -= shift;
                    scroll.set_offset(offset);
                    w.refresh();
                }
            });
        });
    }
    crate::access::input(container, state, name, false, busy)
}

fn field_title(text: SharedString, p: Palette) -> Div {
    label(text, 12., p.ink)
        .font_weight(FontWeight::SEMIBOLD)
        .line_height(dp(18.))
}

fn group(p: Palette) -> Div {
    col()
        .flex_shrink_0()
        .pt(dp(16.))
        .gap(dp(12.))
        .border_t_1()
        .border_color(p.hairline())
}

impl Workspace {
    pub(crate) fn style_editor_layer(&self, w: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let layer = &self.motion.drawer;
        let Some(e) = self.packs.editor.as_ref() else {
            if self.packs.creating {
                return Some(self.style_editor_loading_layer(w, cx));
            }
            return layer.fade_out(w);
        };
        let p = self.p;
        let columns = if self.prefs.stacked_row_layout || narrow_detail(self.size.width) {
            1
        } else {
            2
        };
        let item = |(i, (property, state)): (usize, &(Property, Input))| {
            let title = self.t(property.field());
            let prompt = match property {
                Property::Dictation => Some((
                    "style.pack.dictationPromptHint",
                    "style.pack.promptChars",
                    &e.draft.prompt,
                )),
                Property::Selection => Some((
                    "style.pack.selectionPromptHint",
                    "style.pack.selectionChars",
                    &e.draft.selection_prompt,
                )),
                Property::Voice => Some((
                    "style.pack.voiceEditPromptHint",
                    "style.pack.selectionChars",
                    &e.draft.voice_edit_prompt,
                )),
                _ => None,
            };
            let mut field = col().w_full().gap(dp(8.)).flex_shrink_0();
            if let Some((hint, count, value)) = prompt {
                field = field
                    .child(
                        row()
                            .justify_between()
                            .gap(dp(8.))
                            .child(field_title(title.clone(), p))
                            .child(
                                p.numeric_badge(
                                    self.lang.count(count, value.encode_utf16().count()),
                                    68.,
                                )
                                .rounded_full()
                                .bg(p.ink.opacity(0.06)),
                            ),
                    )
                    .child(paragraph(self.t(hint), 11.5, p.secondary));
            } else {
                field = field.child(field_title(title.clone(), p));
            }
            field
                .child(control(
                    state,
                    title,
                    i,
                    property.height(),
                    radius::md(),
                    e,
                    p,
                ))
                .when(*property == Property::Model, |d| {
                    d.child(paragraph(
                        self.t("style.pack.fieldModelHint"),
                        11.5,
                        p.secondary,
                    ))
                })
        };
        let fields = || e.fields.iter().enumerate();
        let grid = || {
            div()
                .grid()
                .grid_cols(columns)
                .w_full()
                .gap(dp(16.))
                .flex_shrink_0()
        };
        let meta = grid().children(fields().take(4).map(item));
        let model = grid().children(fields().skip(5).take(2).map(item));
        let body = col()
            .gap(dp(16.))
            .p(dp(16.))
            .child(meta)
            .children(fields().skip(4).take(1).map(item))
            .child(model)
            .children(fields().skip(7).map(item))
            .when(!self.packs.selection, |d| {
                d.child(self.runtime_directives(e))
            })
            .child(self.style_metadata(e, columns))
            .child(self.example_list(e, columns, cx));
        let content = OverlayScroll::new("editor-content", p, body)
            .track_scroll(&e.scroll)
            .surface(p.card)
            .flex_1();
        let dock = self.motion.drawer_dock.show(
            e.opened,
            crate::motion::Effect::DrawerContent,
            self.editor_dock(e, cx),
            w,
        );
        Some(self.editor_panel(
            e.opened,
            self.editor_header(e, cx),
            content,
            Some(dock),
            w,
            cx,
        ))
    }

    fn editor_panel(
        &self,
        opened: Instant,
        header: Div,
        content: OverlayScroll,
        dock: Option<AnyElement>,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.p;
        let layer = &self.motion.drawer;
        let narrow = narrow_detail(self.size.width);
        let panel = col()
            .id("style-editor")
            .relative()
            .h_full()
            .bg(p.card)
            .when_else(
                narrow,
                |d| d.w_full(),
                |d| {
                    d.w(dp(760.))
                        .max_w_full()
                        .rounded(radius::dialog())
                        .shadow_xl()
                },
            )
            .occlude()
            .overflow_hidden()
            .on_click(|_, _, cx| cx.stop_propagation())
            .when(narrow, |d| {
                d.child(
                    row().flex_shrink_0().pl(dp(12.)).pt(dp(12.)).child(
                        p.control("editor-back")
                            .named(self.t("style.pack.closeEditor"))
                            .h(dp(32.))
                            .px(dp(8.))
                            .gap(dp(4.))
                            .child(icon("chevLeft", 14., p.text))
                            .child(self.t("modal.back"))
                            .on_press(
                                self.click(cx, |s, w, cx| s.close_style_editor(false, w, cx)),
                            ),
                    ),
                )
            })
            .child(header)
            .child(content)
            .children(dock);
        let effect = if narrow {
            crate::motion::Effect::Section(1)
        } else {
            crate::motion::Effect::Drawer
        };
        row()
            .id("style-backdrop")
            .map(crate::access::modal)
            .absolute()
            .inset_0()
            .size_full()
            .justify_end()
            .occlude()
            .when_else(
                narrow,
                |d| d.pl(dp(crate::shell::SIDEBAR_WIDTH_DP)),
                |d| {
                    d.p(px(16.)).child(layer.scrim(
                        Hsla::from(rgb(0x03050a)).opacity(if p.dark { 0.58 } else { 0.26 }),
                        w,
                    ))
                },
            )
            .on_click(self.click(cx, |s, w, cx| s.close_style_editor(false, w, cx)))
            .child(layer.panel.show(opened, effect, panel, w))
            .into_any_element()
    }

    fn style_editor_loading_layer(&self, w: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.p;
        let opened = self.packs.creating_opened.unwrap_or_else(Instant::now);
        let columns = if self.prefs.stacked_row_layout || narrow_detail(self.size.width) {
            1
        } else {
            2
        };
        let description = self.t(if self.packs.selection {
            "style.pack.selectionPromptEditorDesc"
        } else {
            "style.pack.dictationPromptEditorDesc"
        });
        let pill_skel = |w_dp: f32| {
            div()
                .w(dp(w_dp))
                .h(dp(24.))
                .rounded_full()
                .bg(p.line.opacity(0.75))
                .flex_shrink_0()
        };
        let header = col()
            .flex_shrink_0()
            .gap(dp(8.))
            .px(dp(16.))
            .py(dp(16.))
            .border_b_1()
            .border_color(p.hairline())
            .child(
                row()
                    .gap(dp(12.))
                    .items_start()
                    .child(
                        col()
                            .flex_1()
                            .gap(dp(6.))
                            .child(p.truncated(
                                self.t("style.pack.editorTitle"),
                                15.,
                                FontWeight::SEMIBOLD,
                                p.ink,
                            ))
                            .when(!narrow_detail(self.size.width), |d| {
                                d.child(
                                    row()
                                        .h(dp(24.))
                                        .gap(dp(8.))
                                        .child(pill_skel(64.))
                                        .child(pill_skel(88.)),
                                )
                                .child(paragraph(
                                    description,
                                    12.,
                                    p.secondary,
                                ))
                            }),
                    )
                    .child(
                        div()
                            .w(dp(96.))
                            .h(dp(27.))
                            .rounded(radius::md())
                            .bg(p.line.opacity(0.65))
                            .flex_shrink_0(),
                    )
                    .when(!narrow_detail(self.size.width), |d| {
                        d.child(
                            p.tool("editor-close", "x", self.t("style.pack.closeEditor"))
                                .size(dp(27.))
                                .on_press(
                                    self.click(cx, |s, w, cx| s.close_style_editor(false, w, cx)),
                                ),
                        )
                    }),
            )
            .child(div().min_h(dp(20.)).flex_shrink_0());
        let field_skel = |h_dp: f32| {
            col()
                .w_full()
                .gap(dp(8.))
                .child(
                    div()
                        .w(dp(92.))
                        .h(dp(12.))
                        .rounded(dp(6.))
                        .bg(p.line.opacity(0.75)),
                )
                .child(
                    div()
                        .w_full()
                        .h(dp(h_dp))
                        .rounded(radius::md())
                        .bg(p.bg)
                        .border_1()
                        .border_color(p.line.opacity(0.6)),
                )
        };
        let doc_lines =
            crate::skeleton::fill_rows((self.size.height - 480.).clamp(140., 360.), 26., 5, 14);
        let body = col()
            .gap(dp(16.))
            .p(dp(16.))
            .child(
                div()
                    .grid()
                    .grid_cols(columns)
                    .w_full()
                    .gap(dp(16.))
                    .flex_shrink_0()
                    .children((0..4).map(|_| field_skel(36.))),
            )
            .child(field_skel(76.))
            .child(
                div()
                    .grid()
                    .grid_cols(columns)
                    .w_full()
                    .gap(dp(16.))
                    .flex_shrink_0()
                    .children((0..2).map(|_| field_skel(36.))),
            )
            .child(crate::skeleton::document_lines(
                "style-create-prompt-skel",
                p,
                doc_lines,
            ));
        self.editor_panel(
            opened,
            header,
            OverlayScroll::new("editor-content-loading", p, body)
                .surface(p.card)
                .flex_1(),
            None,
            w,
            cx,
        )
    }
    fn editor_header(&self, e: &Editor, cx: &Context<Self>) -> Div {
        let p = self.p;
        let pack = &e.draft;
        let active = if self.packs.selection {
            self.prefs.selection_polish_style_pack_id == pack.id
        } else {
            self.prefs.active_style_pack_id == pack.id
        };
        let badge = |text| {
            p.badge(text)
                .bg(p.ink.opacity(0.06))
                .rounded_full()
                .px(dp(8.))
                .h(dp(24.))
                .flex_shrink_0()
        };
        let badges = row()
            .gap(dp(8.))
            .w_full()
            .h(dp(24.))
            .overflow_hidden()
            .child(
                badge(self.t("style.pack.imported"))
                    .bg(p.subtle)
                    .text_color(p.blue),
            )
            .child(badge(self.lang.mode(pack.base_mode)))
            .when(active, |d| {
                d.child(
                    badge(self.t("style.pack.active"))
                        .bg(p.ink)
                        .text_color(p.bg),
                )
            })
            .when(e.dirty(), |d| d.child(badge(self.t("style.pack.unsaved"))));
        let description = self.t(if self.packs.selection {
            "style.pack.selectionPromptEditorDesc"
        } else {
            "style.pack.dictationPromptEditorDesc"
        });
        let action = self.t(if active {
            "style.pack.active"
        } else if self.packs.selection {
            "style.pack.useForSelection"
        } else {
            "style.pack.activate"
        });
        let activate_disabled = active || e.saving || self.packs.activating;
        let (action_bg, action_fg) = if active {
            (p.surface, p.text)
        } else if activate_disabled {
            (p.disabled_fill(), p.disabled_text())
        } else {
            (p.ink, p.bg)
        };
        let key = pack.id.clone();
        let activate_shell = if activate_disabled {
            row()
                .id("editor-activate")
                .named(action.clone())
                .justify_center()
                .gap(dp(space::ITEM))
                .rounded(radius::md())
                .whitespace_nowrap()
                .flex_shrink_0()
                .text_size(dp(type_size::CONTROL))
                .font_weight(FontWeight::MEDIUM)
                .bg(action_bg)
                .text_color(action_fg)
                .when(active, |d| d.opacity(0.75))
                .cursor_default()
        } else {
            p.solid("editor-activate", action_bg)
                .text_color(action_fg)
                .named(action.clone())
                .on_press(self.click(cx, move |s, _, cx| s.activate_style(key.clone(), cx)))
        };
        let activate = p
            .morph("editor-activate-morph", activate_shell, action, action_fg)
            .height(27.)
            .pad_x(12.)
            .leading("check", 14., action_fg);
        col()
            .flex_shrink_0()
            .gap(dp(8.))
            .px(dp(16.))
            .py(dp(16.))
            .border_b_1()
            .border_color(p.hairline())
            .child(
                row()
                    .gap(dp(12.))
                    .items_start()
                    .child(
                        col()
                            .flex_1()
                            .gap(dp(6.))
                            .child(p.truncated(
                                self.t("style.pack.editorTitle"),
                                15.,
                                FontWeight::SEMIBOLD,
                                p.ink,
                            ))
                            .when(!narrow_detail(self.size.width), |d| {
                                d.child(badges)
                                    .child(paragraph(description, 12., p.secondary))
                            })
                            .when(narrow_detail(self.size.width) && e.dirty(), |d| {
                                d.child(label(self.t("style.pack.unsaved"), 12., p.secondary))
                            }),
                    )
                    .child(activate)
                    .when(!narrow_detail(self.size.width), |d| {
                        d.child(
                            p.tool("editor-close", "x", self.t("style.pack.closeEditor"))
                                .size(dp(27.))
                                .on_press(
                                    self.click(cx, |s, w, cx| s.close_style_editor(false, w, cx)),
                                ),
                        )
                    }),
            )
            .child(crate::motion::Disclosure {
                id: "style-editor-problem".into(),
                body: Some(
                    div()
                        .w_full()
                        .min_h(dp(20.))
                        .flex_shrink_0()
                        .when_some(e.problem.clone(), |d, text| {
                            d.child(paragraph(text, 12., p.red))
                        }),
                ),
            })
    }

    fn runtime_directives(&self, e: &Editor) -> Div {
        let p = self.p;
        let inner = if let Some(error) = &e.preview_error {
            col().w_full().child(paragraph(error.clone(), 12., p.red))
        } else if let Some(preview) = &e.preview {
            let mut list = col().w_full().gap(dp(12.));
            for (key, body, enabled) in [
                (
                    "Context",
                    &preview.context_premise,
                    preview.includes_context_premise,
                ),
                (
                    "Hotword",
                    &preview.hotword_block,
                    preview.includes_hotword_block,
                ),
                (
                    "History",
                    &preview.history_instruction,
                    preview.includes_history_instruction,
                ),
            ] {
                let t = |suffix| self.t(&format!("style.pack.runtime{key}{suffix}"));
                let status = self.t(if enabled {
                    "style.pack.runtimeActive"
                } else {
                    "style.pack.runtimeInactive"
                });
                list = list.child(
                    col()
                        .gap(dp(4.))
                        .p(dp(12.))
                        .bg(p.bg)
                        .rounded(radius::inner(radius::LG, 8.))
                        .child(
                            row()
                                .justify_between()
                                .child(field_title(t("Title"), p))
                                .child(
                                    p.badge(status)
                                        .text_color(if enabled { p.green } else { p.secondary })
                                        .bg(p.surface)
                                        .rounded_full(),
                                ),
                        )
                        .child(paragraph(t("Desc"), 11.5, p.secondary))
                        .child(paragraph(
                            if enabled && !body.is_empty() {
                                SharedString::from(body.clone())
                            } else {
                                t("Empty")
                            },
                            12.,
                            if enabled { p.text } else { p.secondary },
                        )),
                );
            }
            list.child(paragraph(
                self.t("style.pack.runtimePreviewOmittedFrontApp"),
                11.5,
                p.secondary,
            ))
        } else {
            col()
                .w_full()
                .gap(dp(12.))
                .child(crate::skeleton::list_rows_sized(
                    "style-runtime-skel",
                    p,
                    3,
                    76.,
                    12.,
                    false,
                ))
                .child(paragraph(
                    self.t("style.pack.runtimePreviewOmittedFrontApp"),
                    11.5,
                    p.secondary,
                ))
        };
        group(p)
            .child(
                col()
                    .gap(dp(4.))
                    .child(field_title(self.t("style.pack.runtimeTitle"), p))
                    .child(paragraph(
                        self.t("style.pack.runtimeDesc"),
                        12.,
                        p.secondary,
                    )),
            )
            .child(crate::motion::Disclosure {
                id: "style-runtime-body".into(),
                body: Some(inner),
            })
    }

    fn style_metadata(&self, e: &Editor, columns: u16) -> Div {
        let p = self.p;
        let pack = &e.initial;
        let updated = pack
            .updated_at
            .as_deref()
            .and_then(openless_core::timestamps::local_timestamp)
            .map(|date| date.strftime("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_else(|| pack.updated_at.clone().unwrap_or_else(|| "—".into()));
        col()
            .gap(dp(10.))
            .flex_shrink_0()
            .child(field_title(self.t("style.pack.metaTitle"), p))
            .child(
                div()
                    .grid()
                    .grid_cols(if columns == 1 { 1 } else { 3 })
                    .w_full()
                    .gap(dp(12.))
                    .children(
                        [
                            ("style.pack.metaSource", self.t("style.pack.imported")),
                            ("style.pack.metaBaseMode", self.lang.mode(pack.base_mode)),
                            ("style.pack.metaUpdatedAt", updated.into()),
                        ]
                        .map(|(name, value)| {
                            col()
                                .gap(dp(4.))
                                .p(dp(12.))
                                .rounded(radius::inner(radius::DIALOG, 16.))
                                .bg(p.bg)
                                .child(paragraph(self.t(name), 11.5, p.secondary))
                                .child(paragraph(value, 13., p.ink))
                        }),
                    ),
            )
    }

    fn example_list(&self, e: &Editor, columns: u16, cx: &Context<Self>) -> Div {
        let p = self.p;
        let add = |id: &'static str| {
            p.button(id, self.t("style.pack.addExample"))
                .h(dp(28.))
                .when(!e.saving, |d| {
                    d.on_press(self.click(cx, |s, w, cx| s.add_style_example(w, cx)))
                })
        };
        col()
            .gap(dp(12.))
            .flex_shrink_0()
            .child(
                row()
                    .gap(dp(12.))
                    .child(
                        col()
                            .gap(dp(4.))
                            .flex_1()
                            .child(field_title(self.t("style.pack.examplesTitle"), p))
                            .child(paragraph(
                                self.t("style.pack.examplesDesc"),
                                12.,
                                p.secondary,
                            )),
                    )
                    .child(add("add-example")),
            )
            .child(crate::motion::Disclosure {
                id: "style-examples-body".into(),
                body: Some(
                    col()
                        .w_full()
                        .gap(dp(12.))
                        .when(e.examples.is_empty(), |d| {
                            d.child(
                                self.empty_state(
                                    "style-examples-empty",
                                    EmptySize::Row,
                                    EmptyKind::FirstUse,
                                    self.t("emptyStates.firstUse.examplesTitle"),
                                )
                                .primary(EmptyAction::new(
                                    "first-example",
                                    self.t("emptyStates.firstUse.examplesAdd"),
                                    self.click(cx, |s, w, cx| s.add_style_example(w, cx)),
                                )),
                            )
                        })
                        .children(e.examples.iter().enumerate().map(|(i, fields)| {
                            let key = fields[0].entity_id();
                            let start = e.fields.len() + i * 3;
                            let inner_r = radius::inner(radius::LG, 8.);
                            let heading = row()
                                .gap(dp(8.))
                                .child(
                                    p.numeric(format!("#{}", i + 1), 12., p.secondary)
                                        .min_w(dp(24.))
                                        .flex_shrink_0(),
                                )
                                .child(
                                    control(
                                        &fields[0],
                                        example_title(self.lang, i),
                                        start,
                                        36.,
                                        inner_r,
                                        e,
                                        p,
                                    )
                                    .flex_1(),
                                )
                                .child(
                                    p.tool(
                                        ("remove-example", key),
                                        "trash",
                                        self.t("common.delete"),
                                    )
                                    .rounded(inner_r)
                                    .when(!e.saving, |d| {
                                        d.on_press(self.click(cx, move |s, w, cx| {
                                            s.remove_style_example(key, w, cx)
                                        }))
                                    }),
                                );
                            let text = div()
                                .grid()
                                .grid_cols(columns)
                                .gap(dp(12.))
                                .w_full()
                                .children(
                                    [
                                        ("style.pack.exampleInput", 1),
                                        ("style.pack.exampleOutput", 2),
                                    ]
                                    .map(|(name, n)| {
                                        col().gap(dp(8.)).child(field_title(self.t(name), p)).child(
                                            control(
                                                &fields[n],
                                                self.t(name),
                                                start + n,
                                                110.,
                                                inner_r,
                                                e,
                                                p,
                                            ),
                                        )
                                    }),
                                );
                            group(p).child(heading).child(text)
                        })),
                ),
            })
    }

    fn editor_dock(&self, e: &Editor, cx: &Context<Self>) -> Div {
        let p = self.p;
        let active = e.dirty();
        let narrow = narrow_detail(self.size.width);
        let pill = |id: &'static str| {
            row()
                .id(id)
                .gap(dp(6.))
                .items_center()
                .flex_shrink_0()
        };
        let ghost = |key: &'static str, glyph: &str, ink: Hsla| {
            let name = self.t(key);
            p.control(key)
                .named(name.clone())
                .px(dp(10.))
                .h(dp(27.))
                .rounded_full()
                .text_color(ink)
                .child(icon(glyph, 14., ink))
                .when_else(
                    narrow,
                    |d| d.hover_label(name.clone()),
                    |d| d.child(name.clone()),
                )
        };
        let id = e.initial.id.clone();
        let publish = self.packs.market.signed_in;
        let publish_key = if e.initial.origin_pack_id.is_some() {
            "style.pack.updateMarketplace"
        } else {
            "style.pack.publishMarketplace"
        };
        let publish_label = self.t(publish_key);
        let publish_shell = p
            .control("editor-publish-btn")
            .named(publish_label.clone())
            .rounded_full()
            .text_color(p.text)
            .when_else(
                publish && !e.saving,
                |d| d.on_press(self.click(cx, |s, w, cx| s.save_style(true, w, cx))),
                |d| {
                    let hint = self.t("style.pack.publishDisabledHint");
                    d.opacity(0.55).cursor_default().hover_label(hint)
                },
            );
        let left = pill("style-share")
            .child(
                ghost("style.pack.exportZip", "archive", p.text).when(!e.saving, |d| {
                    d.on_press(self.click(cx, move |s, _, cx| {
                        if s.packs.editor.as_ref().is_some_and(Editor::dirty) {
                            s.toast_action(
                                s.t("style.pack.exportDirtyFirst"),
                                s.t("desktop.saveAndExport"),
                                std::rc::Rc::new(|s, w, cx| s.save_style_with(false, true, w, cx)),
                                cx,
                            );
                        } else {
                            s.export_style(&id, cx);
                        }
                    }))
                }),
            )
            .child(
                p.morph("editor-publish-morph", publish_shell, publish_label, p.text)
                    .height(27.)
                    .pad_x(10.)
                    .leading("cloud", 14., p.text),
            );
        let save_label = self.t("style.pack.save");
        let save_name = self.t(if e.saving {
            "common.saving"
        } else {
            "style.pack.save"
        });
        let save_enabled = active && !e.saving;
        let (save_bg, save_fg) = if save_enabled {
            (p.ink, p.bg)
        } else {
            (p.disabled_fill(), p.disabled_text())
        };
        let save_shell = if save_enabled {
            p.solid("save-style", save_bg)
                .named(save_name)
                .rounded_full()
                .text_color(save_fg)
                .on_press(self.click(cx, |s, w, cx| s.save_style(false, w, cx)))
        } else {
            row()
                .id("save-style")
                .named(save_name)
                .justify_center()
                .gap(dp(space::ITEM))
                .rounded_full()
                .whitespace_nowrap()
                .flex_shrink_0()
                .text_size(dp(type_size::CONTROL))
                .font_weight(FontWeight::MEDIUM)
                .bg(save_bg)
                .text_color(save_fg)
                .cursor_default()
        };
        let right = pill("style-changes")
            .child(ghost("style.pack.revert", "refresh", p.text).when_else(
                save_enabled,
                |d| d.on_press(self.click(cx, |s, w, cx| s.restore_style(w, cx))),
                |d| d.opacity(0.45).cursor_default(),
            ))
            .child({
                let trigger = ghost("style.pack.deleteImported", "trash", p.red);
                if e.saving {
                    trigger.opacity(0.45).cursor_default().into_any_element()
                } else {
                    self.style_delete_trigger("editor", &e.initial, trigger, cx)
                }
            })
            .child(
                p.morph("save-style", save_shell, save_label, save_fg)
                    .height(27.)
                    .pad_x(12.)
                    .leading("check", 14., save_fg)
                    .busy(e.saving),
            );
        row()
            .px(dp(if narrow { 8. } else { 16. }))
            .py(dp(if narrow { 8. } else { 10. }))
            .flex_shrink_0()
            .bg(p.card)
            .border_t_1()
            .border_color(p.hairline())
            .gap(dp(10.))
            .flex_wrap()
            .justify_between()
            .child(left)
            .child(right)
    }
}
