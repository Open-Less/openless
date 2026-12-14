use super::*;
use gpui::{
    Animation, AnimationExt, Entity, FocusHandle, Subscription, anchored, deferred, point,
};
use gpui_component::input::{InputEvent, InputState};
use openless_core::{StylePackExample, StylePackRuntimeDiagnostics};

struct Field {
    state: Entity<InputState>,
    _subscription: Subscription,
}

impl Field {
    fn new(
        text: &str,
        multiline: bool,
        hint: String,
        window: &mut Window,
        cx: &mut Context<Desktop>,
    ) -> Self {
        let state = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .multi_line(multiline)
                .placeholder(hint);
            input.set_value(text.to_owned(), window, cx);
            input
        });
        let subscription = cx.subscribe(&state, |view, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                if let Some(editor) = view.style_editor.as_mut() {
                    editor.preview = None;
                }
                cx.notify();
            }
        });
        Self {
            state,
            _subscription: subscription,
        }
    }

    fn value(&self, cx: &Context<Desktop>) -> String {
        self.state.read(cx).value().to_string()
    }

    fn optional(&self, cx: &Context<Desktop>) -> Option<String> {
        let value = self.value(cx);
        (!value.trim().is_empty()).then_some(value)
    }

    fn input(&self, height: f32, view: &Desktop) -> super::super::components::OlTextField {
        let field = view.text_field(&self.state);
        if height > 0. {
            field.multiline(height)
        } else {
            field
        }
    }
}

struct Example {
    title: Field,
    input: Field,
    output: Field,
}

impl Example {
    fn new(example: &StylePackExample, window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        Self {
            title: Field::new(
                example.title.as_deref().unwrap_or_default(),
                false,
                String::new(),
                window,
                cx,
            ),
            input: Field::new(&example.input, true, String::new(), window, cx),
            output: Field::new(&example.output, true, String::new(), window, cx),
        }
    }

    fn draft(&self, cx: &Context<Desktop>) -> StylePackExample {
        StylePackExample {
            title: self.title.optional(cx),
            input: self.input.value(cx),
            output: self.output.value(cx),
        }
    }
}

pub(in crate::desktop) struct StyleEditor {
    original: StylePack,
    fields: std::collections::BTreeMap<&'static str, Field>,
    examples: Vec<Example>,
    preview: Option<Box<StylePackRuntimeDiagnostics>>,
    focus: FocusHandle,
    selection: bool,
    diagnostic_open: bool,
}

impl StyleEditor {
    pub(in crate::desktop) fn id(&self) -> gpui::EntityId {
        self.fields["fieldName"].state.entity_id()
    }

    fn new(
        pack: StylePack,
        view: &Desktop,
        window: &mut Window,
        cx: &mut Context<Desktop>,
    ) -> Self {
        let tags = pack.tags.join(", ");
        let mut fields = std::collections::BTreeMap::new();
        for (key, text, multiline) in [
            ("fieldName", pack.name.as_str(), false),
            (
                "fieldAuthor",
                pack.author.as_deref().unwrap_or_default(),
                false,
            ),
            ("fieldVersion", pack.version.as_str(), false),
            ("fieldTags", tags.as_str(), false),
            ("fieldDescription", pack.description.as_str(), true),
            (
                "fieldModel",
                pack.recommended_model.as_deref().unwrap_or_default(),
                false,
            ),
            (
                "fieldCompatibility",
                pack.compatible_app_version.as_deref().unwrap_or_default(),
                false,
            ),
            ("dictationPromptTitle", pack.prompt.as_str(), true),
            ("selectionPromptTitle", pack.selection_prompt.as_str(), true),
            (
                "voiceEditPromptTitle",
                pack.voice_edit_prompt.as_str(),
                true,
            ),
        ] {
            let hint = if key == "voiceEditPromptTitle" {
                "style.pack.voiceEditPromptPlaceholder".into()
            } else {
                format!("style.pack.{key}Placeholder")
            };
            let translated = view.t(&hint);
            fields.insert(
                key,
                Field::new(
                    text,
                    multiline,
                    if translated == hint {
                        String::new()
                    } else {
                        translated
                    },
                    window,
                    cx,
                ),
            );
        }
        let examples = pack
            .examples
            .iter()
            .map(|e| Example::new(e, window, cx))
            .collect();
        Self {
            original: pack,
            fields,
            examples,
            preview: None,
            focus: cx.focus_handle(),
            selection: view.style_selection,
            diagnostic_open: false,
        }
    }

    fn draft(&self, cx: &Context<Desktop>) -> StylePack {
        let f = &self.fields;
        StylePack {
            name: f["fieldName"].value(cx),
            description: f["fieldDescription"].value(cx),
            author: f["fieldAuthor"].optional(cx),
            version: f["fieldVersion"].value(cx),
            tags: f["fieldTags"]
                .value(cx)
                .split([',', '，'])
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
                .collect(),
            recommended_model: f["fieldModel"].optional(cx),
            compatible_app_version: f["fieldCompatibility"].optional(cx),
            prompt: f["dictationPromptTitle"].value(cx),
            selection_prompt: f["selectionPromptTitle"].value(cx),
            voice_edit_prompt: f["voiceEditPromptTitle"].value(cx),
            examples: self.examples.iter().map(|row| row.draft(cx)).collect(),
            ..self.original.clone()
        }
    }
}

impl Desktop {
    pub(super) fn open_pack(
        &mut self,
        pack: StylePack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pending {
            return;
        }
        let editor = StyleEditor::new(pack, self, window, cx);
        editor.fields["fieldName"]
            .state
            .update(cx, |input, cx| input.focus(window, cx));
        self.style_editor = Some(editor);
        self.notice = None;
        cx.notify();
    }

    pub(in crate::desktop) fn save_pack(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.style_editor else {
            return;
        };
        if self.pending {
            return;
        }
        let mut draft = editor.draft(cx);
        let entity = editor.id();
        let original = editor.original.clone();
        let backend = self.backend.clone();
        let sender = self.sender.clone();
        let error = self.t("common.operationFailed");
        self.perform(cx, async move {
            if draft.id.is_empty() {
                backend.create_style_pack(draft)?;
            } else {
                let current = backend.get_style_pack(&draft.id)?;
                // A hotkey or icon change can update these fields while the sheet is open.
                let expected = StylePack {
                    active: current.active,
                    enabled: current.enabled,
                    icon_path: current.icon_path.clone(),
                    updated_at: current.updated_at.clone(),
                    ..original
                };
                anyhow::ensure!(expected == current, "{error}");
                draft.enabled = current.enabled;
                backend.update_style_pack(draft)?;
            }
            let _ = sender.send(crate::Message::StyleSaved(entity)).await;
            Ok(())
        });
    }

    fn close_pack(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let Some(editor) = self.style_editor.as_ref() else {
            return;
        };
        if editor.draft(cx) == editor.original {
            self.style_editor = None;
            self.notice = None;
            window.focus(&self.focus);
            cx.notify();
            return;
        }
        let entity = editor.id();
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            &self.t("style.pack.discardCloseConfirm"),
            None,
            &[
                gpui::PromptButton::ok(self.t("common.confirmAction")),
                gpui::PromptButton::cancel(self.t("common.cancel")),
            ],
            cx,
        );
        cx.spawn_in(window, async move |view, cx| {
            if matches!(answer.await, Ok(0)) {
                let _ = view.update_in(cx, |view, window, cx| {
                    if view.style_editor.as_ref().is_some_and(|e| e.id() == entity) {
                        view.style_editor = None;
                        view.notice = None;
                        window.focus(&view.focus);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    fn editor_field(&self, editor: &StyleEditor, key: &'static str, height: f32) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .flex_1()
            .child(self.label(self.t(&format!("style.pack.{key}"))))
            .child(editor.fields[key].input(height, self))
    }

    fn prompt_field(
        &self,
        editor: &StyleEditor,
        key: &'static str,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let field = &editor.fields[key];
        let count = field.state.read(cx).value().encode_utf16().count();
        let hint = format!("style.pack.{}Hint", key.trim_end_matches("Title"));
        div()
            .flex()
            .flex_col()
            .gap_2()
            .flex_shrink_0()
            .child(
                self.row()
                    .justify_between()
                    .flex_wrap()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.t(&format!("style.pack.{key}"))),
                    )
                    .child(
                        self.pack_chip(
                            self.t("style.pack.promptChars")
                                .replace("{{count}}", &count.to_string()),
                            false,
                        ),
                    ),
            )
            .child(self.label(self.t(&hint)))
            .child(field.input(height, self))
    }

    fn diagnostics_panel(&self, editor: &StyleEditor, cx: &Context<Self>) -> Div {
        let mut panel = self
            .card()
            .rounded(px(14. * self.scale()))
            .bg(self.colors.card)
            .flex_shrink_0()
            .child(
                self.row()
                    .justify_between()
                    .flex_wrap()
                    .child(self.t("style.pack.runtimeTitle"))
                    .child(self.button(
                        "toggle-runtime",
                        self.t(if editor.diagnostic_open {
                            "common.hide"
                        } else {
                            "common.show"
                        }),
                        cx,
                        |view, _, cx| {
                            let Some(editor) = view.style_editor.as_mut() else {
                                return;
                            };
                            editor.diagnostic_open = !editor.diagnostic_open;
                            if editor.diagnostic_open && editor.preview.is_none() {
                                editor.preview = Some(Box::new(
                                    view.backend.preview_style_pack_runtime(&editor.draft(cx)),
                                ));
                            }
                            cx.notify();
                        },
                    )),
            )
            .child(self.label(self.t("style.pack.runtimeDesc")));
        if editor.diagnostic_open {
            if let Some(report) = editor.preview.as_ref() {
                for (part, included) in [
                    ("Context", report.includes_context_premise),
                    ("Hotword", report.includes_hotword_block),
                    ("History", report.includes_history_instruction),
                ] {
                    let prefix = format!("style.pack.runtime{part}");
                    panel = panel.child(
                        self.row()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(self.t(&format!("{prefix}Title")))
                                    .child(self.label(self.t(&format!(
                                        "{prefix}{}",
                                        if included { "Desc" } else { "Empty" }
                                    )))),
                            )
                            .child(self.pack_chip(
                                self.t(if included {
                                    "style.pack.runtimeActive"
                                } else {
                                    "style.pack.runtimeInactive"
                                }),
                                included,
                            )),
                    );
                }
                panel = panel
                    .child(self.label(self.t("style.pack.runtimePreviewOmittedFrontApp")))
                    .child(
                        div()
                            .id("full-prompt")
                            .max_h(px(205. * self.scale()))
                            .overflow_y_scroll()
                            .child(
                                self.label(report.multi_turn_prompt.clone())
                                    .font_family("monospace"),
                            ),
                    );
            } else {
                panel = panel.child(self.button(
                    "refresh-runtime",
                    self.t("common.refresh"),
                    cx,
                    |view, _, cx| {
                        if let Some(editor) = view.style_editor.as_mut() {
                            editor.preview = Some(Box::new(
                                view.backend.preview_style_pack_runtime(&editor.draft(cx)),
                            ));
                            cx.notify();
                        }
                    },
                ));
            }
        }
        panel
    }

    fn editor_examples(&self, editor: &StyleEditor, narrow: bool, cx: &Context<Self>) -> Div {
        let mut examples = div().flex().flex_col().gap_3().flex_shrink_0().child(
            self.row()
                .justify_between()
                .flex_wrap()
                .child(
                    div()
                        .flex_1()
                        .child(self.t("style.pack.examplesTitle"))
                        .child(self.label(self.t("style.pack.examplesDesc"))),
                )
                .child(
                    self.button(
                        "add-example",
                        self.t("style.pack.addExample"),
                        cx,
                        |view, window, cx| {
                            if view.pending {
                                return;
                            }
                            if let Some(editor) = view.style_editor.as_mut() {
                                let row = Example::new(&StylePackExample::default(), window, cx);
                                row.title
                                    .state
                                    .update(cx, |field, cx| field.focus(window, cx));
                                editor.examples.push(row);
                                cx.notify();
                            }
                        },
                    )
                    .child(crate::assets::icon("plus")),
                ),
        );
        if editor.examples.is_empty() {
            examples = examples.child(self.label(self.t("style.pack.examplesEmpty")).p_3());
        }
        for (i, row) in editor.examples.iter().enumerate() {
            let mut pair = div().flex().gap_3().when(narrow, |p| p.flex_col());
            for (key, field) in [
                ("style.pack.exampleInput", &row.input),
                ("style.pack.exampleOutput", &row.output),
            ] {
                pair = pair.child(
                    div()
                        .min_w_0()
                        .when(!narrow, |n| n.flex_1())
                        .child(self.label(self.t(key)))
                        .child(field.input(106., self)),
                );
            }
            examples = examples.child(
                self.card()
                    .rounded(px(14. * self.scale()))
                    .flex_shrink_0()
                    .child(
                        self.row()
                            .child(self.label(format!("#{}", i + 1)))
                            .child(div().flex_1().min_w_0().child(row.title.input(0., self)))
                            .child(self.icon_button(
                                ("remove-example", i),
                                "trash",
                                self.t("common.delete"),
                                cx,
                                move |view, _, cx| {
                                    if view.pending {
                                        return;
                                    }
                                    if let Some(editor) =
                                        view.style_editor.as_mut().filter(|e| i < e.examples.len())
                                    {
                                        editor.examples.remove(i);
                                        cx.notify();
                                    }
                                },
                            )),
                    )
                    .child(pair),
            );
        }
        examples
    }

    fn editor_dock(&self, editor: &StyleEditor, dirty: bool, cx: &Context<Self>) -> Div {
        let existing = !editor.original.id.is_empty();
        let builtin = editor.original.kind == StylePackKind::Builtin;
        let s = self.scale();
        let c = self.colors;
        let mut pill = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(6. * s))
            .px(px(10. * s))
            .py(px(6. * s))
            .rounded_full()
            .bg(c.surface)
            .border_1()
            .border_color(c.line)
            .shadow(c.shadow_popover());
        if existing {
            let id = editor.original.id.clone();
            pill = pill.child(self.ol_button_icon(
                "export-editor",
                "archive",
                self.t("style.pack.exportZip"),
                ButtonVariant::Ghost,
                ButtonSize::Sm,
                cx,
                move |view, _, cx| {
                    if dirty {
                        view.notice = Some(view.t("style.pack.exportDirtyFirst"));
                        cx.notify();
                    } else {
                        view.export_pack(id.clone(), false, cx);
                    }
                },
            ));
        }
        pill = pill.child(
            self.ol_button(
                "revert",
                self.t("style.pack.revert"),
                ButtonVariant::Ghost,
                ButtonSize::Sm,
                cx,
                |view, window, cx| {
                    if let Some(editor) = &view.style_editor {
                        view.open_pack(editor.original.clone(), window, cx);
                    }
                },
            )
            .when(!dirty, |b| b.opacity(0.45)),
        );
        if existing {
            let id = editor.original.id.clone();
            let key = if builtin {
                "style.pack.resetBuiltin"
            } else {
                "style.pack.deleteImported"
            };
            pill = pill.child(self.ol_button(
                "remove-pack",
                self.t(key),
                if builtin {
                    ButtonVariant::Ghost
                } else {
                    ButtonVariant::DangerGhost
                },
                ButtonSize::Sm,
                cx,
                move |view, window, cx| {
                    view.confirm_remove_pack(id.clone(), builtin, window, cx)
                },
            ));
        }
        pill = pill.child(self.ol_button(
            "save-pack",
            self.t(if self.pending {
                "common.saving"
            } else {
                "style.pack.save"
            }),
            ButtonVariant::Primary,
            ButtonSize::Sm,
            cx,
            |view, _, cx| view.save_pack(cx),
        ));
        div()
            .w_full()
            .px(px(16. * s))
            .py(px(12. * s))
            .flex()
            .justify_end()
            .flex_shrink_0()
            .child(pill)
    }

    pub(super) fn pack_editor(
        &self,
        editor: &StyleEditor,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let s = self.scale();
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) / s - 32.).min(760.);
        let narrow = width < 540.;
        let draft = editor.draft(cx);
        let dirty = draft != editor.original;
        let prefs = self.backend.get_preferences();
        let current = if editor.selection {
            prefs.selection_polish_style_pack_id
        } else {
            prefs.active_style_pack_id
        };
        let mut header = self
            .row()
            .flex_wrap()
            .flex_shrink_0()
            .p(px(16. * s))
            .border_b_1()
            .border_color(self.colors.line);
        if let Some(stored) = self.data.packs.iter().find(|p| p.id == draft.id) {
            header = header.child(self.pack_icon(stored, 0, cx));
            if stored.icon_path.is_some() {
                let id = draft.id.clone();
                header = header.child(self.icon_button(
                    "reset-icon",
                    "refresh",
                    self.t("style.pack.resetIcon"),
                    cx,
                    move |view, _, cx| view.change_icon(id.clone(), true, cx),
                ));
            }
        }
        header = header.child(
            div()
                .flex_1()
                .min_w(px(180. * s))
                .child(
                    self.row()
                        .flex_wrap()
                        .child(
                            div()
                                .text_size(px(17. * s))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(self.t("style.pack.editorTitle")),
                        )
                        .child(self.pack_chip(
                            self.t(if draft.kind == StylePackKind::Builtin {
                                "style.pack.builtin"
                            } else {
                                "style.pack.imported"
                            }),
                            false,
                        ))
                        .when(dirty, |b| {
                            b.child(self.pack_chip(self.t("style.pack.unsaved"), true))
                        }),
                )
                .child(self.label(self.t(if editor.selection {
                    "style.pack.selectionPromptEditorDesc"
                } else {
                    "style.pack.dictationPromptEditorDesc"
                }))),
        );
        if !draft.id.is_empty() {
            let id = draft.id.clone();
            let active = id == current;
            header = header.child(self.ol_button(
                "activate-editor",
                self.t(if active {
                    "style.pack.current"
                } else {
                    "style.pack.activate"
                }),
                if active {
                    ButtonVariant::Tertiary
                } else {
                    ButtonVariant::Blue
                },
                ButtonSize::Sm,
                cx,
                move |view, _, cx| {
                    if !active {
                        view.activate_pack(id.clone(), cx);
                    }
                },
            ));
        }
        header = header.child(self.icon_button(
            "close-editor",
            "x",
            self.t("style.pack.closeEditor"),
            cx,
            |view, window, cx| view.close_pack(window, cx),
        ));
        let mut body = div().flex().flex_col().gap(px(16. * s)).p(px(18. * s));
        for pair in [
            ["fieldName", "fieldAuthor"],
            ["fieldVersion", "fieldTags"],
            ["fieldDescription", ""],
            ["fieldModel", "fieldCompatibility"],
        ] {
            let mut row = div().flex().gap(px(14. * s)).when(narrow, |r| r.flex_col());
            for key in pair.into_iter().filter(|k| !k.is_empty()) {
                row = row.child(
                    self.editor_field(
                        editor,
                        key,
                        if key == "fieldDescription" { 72. } else { 0. },
                    )
                    .when(narrow, |f| f.flex_none()),
                );
            }
            body = body.child(row.flex_shrink_0());
        }
        if editor.selection {
            body = body
                .child(self.prompt_field(editor, "selectionPromptTitle", 205., cx))
                .child(self.prompt_field(editor, "voiceEditPromptTitle", 150., cx));
        } else {
            body = body
                .child(self.prompt_field(editor, "dictationPromptTitle", 280., cx))
                .child(self.diagnostics_panel(editor, cx));
        }
        body = body
            .child(
                self.row()
                    .flex_wrap()
                    .child(self.label(self.t("style.pack.metaBaseMode")))
                    .child(self.pack_chip(self.mode_label(draft.base_mode), false))
                    .when_some(draft.updated_at, |r, date| {
                        r.child(self.label(self.t("style.pack.metaUpdatedAt")))
                            .child(self.label(date))
                    }),
            )
            .child(self.editor_examples(editor, narrow, cx));
        let panel = div()
            .id("editor-panel")
            .track_focus(&editor.focus)
            .occlude()
            .h_full()
            .w(px(width * s))
            .flex()
            .flex_col()
            .rounded(px(28. * s))
            .overflow_hidden()
            .bg(self.colors.surface_raised)
            .border_1()
            .border_color(self.colors.line)
            .shadow(self.colors.shadow_dialog())
            .capture_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if key.key == "escape" {
                    view.close_pack(window, cx);
                    cx.stop_propagation();
                } else if key.key == "s" && (key.modifiers.platform || key.modifiers.control) {
                    view.save_pack(cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down_out(cx.listener(|view, _, window, cx| view.close_pack(window, cx)))
            .child(header)
            .child(
                div()
                    .id("editor-content")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
            .when_some(self.notice.clone(), |panel, msg| {
                panel.child(self.label(msg).px_4().py_2().line_clamp(3))
            })
            .child(self.editor_dock(editor, dirty, cx));
        let transition = Animation::new(std::time::Duration::from_millis(170))
            .with_easing(gpui::ease_out_quint());
        let overlay = div()
            .occlude()
            .w(viewport.width)
            .h(viewport.height)
            .flex()
            .justify_end()
            .p(px(16. * s))
            .bg(self.colors.overlay_bg)
            .child(
                panel.with_animation("style-sheet", transition, move |panel, t| {
                    panel.relative().left(px((1. - t) * 45. * s)).opacity(t)
                }),
            );
        deferred(anchored().position(point(px(0.), px(0.))).child(overlay))
            .with_priority(2)
            .into_any_element()
    }
}
