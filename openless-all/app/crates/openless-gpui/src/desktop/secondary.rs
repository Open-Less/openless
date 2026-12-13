use super::{Desktop, Page};
use gpui::{Context, Div, Entity, FontWeight, Window, div, prelude::*, px};
use gpui_component::input::{Input, InputState};
use openless_core::{
    app_style_routing::AppStyleAssignment,
    style_packs::{StylePack, StylePackKind},
};

pub(super) struct StyleEditor {
    original: StylePack,
    fields: Vec<(&'static str, Entity<InputState>)>,
    examples: Vec<(Entity<InputState>, Entity<InputState>)>,
}

impl StyleEditor {
    pub(super) fn id(&self) -> gpui::EntityId {
        self.fields[0].1.entity_id()
    }

    fn new(pack: StylePack, window: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let mut editor = |value: &str, rows: usize| {
            cx.new(|cx| {
                let mut state = InputState::new(window, cx);
                if rows > 1 {
                    state = state.auto_grow(rows, 18);
                }
                state.set_value(value.to_string(), window, cx);
                state
            })
        };
        let fields = vec![
            ("fieldName", editor(&pack.name, 1)),
            ("fieldDescription", editor(&pack.description, 2)),
            ("dictationPromptTitle", editor(&pack.prompt, 6)),
            ("selectionPromptTitle", editor(&pack.selection_prompt, 4)),
            ("voiceEditPromptTitle", editor(&pack.voice_edit_prompt, 4)),
            (
                "fieldAuthor",
                editor(pack.author.as_deref().unwrap_or_default(), 1),
            ),
            ("fieldVersion", editor(&pack.version, 1)),
            ("fieldTags", editor(&pack.tags.join(", "), 1)),
            (
                "fieldModel",
                editor(pack.recommended_model.as_deref().unwrap_or_default(), 1),
            ),
            (
                "fieldCompatibility",
                editor(
                    pack.compatible_app_version.as_deref().unwrap_or_default(),
                    1,
                ),
            ),
        ];
        let examples = pack
            .examples
            .iter()
            .map(|example| (editor(&example.input, 2), editor(&example.output, 2)))
            .collect();
        Self {
            original: pack,
            fields,
            examples,
        }
    }

    fn draft(&self, cx: &Context<Desktop>) -> StylePack {
        let mut draft = self.original.clone();
        let value = |index: usize| self.fields[index].1.read(cx).value().to_string();
        let optional = |index| {
            let text = value(index);
            (!text.trim().is_empty()).then_some(text)
        };
        draft.name = value(0);
        draft.description = value(1);
        draft.prompt = value(2);
        draft.selection_prompt = value(3);
        draft.voice_edit_prompt = value(4);
        draft.author = optional(5);
        draft.version = value(6);
        draft.tags = value(7)
            .split([',', '，'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect();
        draft.recommended_model = optional(8);
        draft.compatible_app_version = optional(9);
        draft.examples = self
            .examples
            .iter()
            .enumerate()
            .map(
                |(i, (input, output))| openless_core::style_packs::StylePackExample {
                    title: self
                        .original
                        .examples
                        .get(i)
                        .and_then(|ex| ex.title.clone()),
                    input: input.read(cx).value().to_string(),
                    output: output.read(cx).value().to_string(),
                },
            )
            .collect();
        draft
    }
}

impl Desktop {
    fn open_pack(&mut self, pack: StylePack, window: &mut Window, cx: &mut Context<Self>) {
        let editor = StyleEditor::new(pack, window, cx);
        editor.fields[0]
            .1
            .update(cx, |field, cx| field.focus(window, cx));
        self.style_editor = Some(editor);
        cx.notify();
    }

    pub(super) fn save_pack(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.style_editor.as_ref() else {
            return;
        };
        if self.pending {
            return;
        }
        let draft = editor.draft(cx);
        let entity = editor.id();
        let backend = self.backend.clone();
        let sender = self.sender.clone();
        self.perform(cx, async move {
            let id = draft.id.clone();
            if id.is_empty() {
                backend.create_style_pack(draft)?;
            } else {
                backend.update_style_pack(draft)?;
            }
            let _ = sender.send(crate::Message::StyleSaved(entity)).await;
            Ok(())
        });
    }

    fn pack_editor(&self, editor: &StyleEditor, cx: &Context<Self>) -> Div {
        let mut panel = self.card().child(
            self.row()
                .child(
                    div()
                        .flex_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.t("style.pack.editorTitle")),
                )
                .child(
                    self.button(
                        "save-style",
                        self.t("style.pack.save"),
                        cx,
                        |view, _, cx| view.save_pack(cx),
                    )
                    .bg(self.colors.ink)
                    .text_color(self.colors.surface),
                )
                .child(self.icon_button(
                    "discard-style",
                    "x",
                    self.t("style.pack.closeEditor"),
                    cx,
                    |view, window, cx| {
                        if view.pending {
                            return;
                        }
                        let Some(editor) = view.style_editor.as_ref() else {
                            return;
                        };
                        if editor.draft(cx) == editor.original {
                            view.style_editor = None;
                            cx.notify();
                            return;
                        }
                        let reply = window.prompt(
                            gpui::PromptLevel::Warning,
                            &view.t("style.pack.discardCloseConfirm"),
                            None,
                            &[
                                gpui::PromptButton::ok(view.t("common.confirmAction")),
                                gpui::PromptButton::cancel(view.t("common.cancel")),
                            ],
                            cx,
                        );
                        let entity = editor.fields[0].1.entity_id();
                        cx.spawn(async move |view, cx| {
                            if matches!(reply.await, Ok(0)) {
                                let _ = view.update(cx, |view, cx| {
                                    if view
                                        .style_editor
                                        .as_ref()
                                        .is_some_and(|e| e.fields[0].1.entity_id() == entity)
                                    {
                                        view.style_editor = None;
                                        cx.notify();
                                    }
                                });
                            }
                        })
                        .detach();
                    },
                )),
        );
        for (key, field) in &editor.fields {
            panel = panel
                .child(self.label(self.t(&format!("style.pack.{key}"))))
                .child(Input::new(field).disabled(self.pending));
        }
        panel = panel.child(
            self.row()
                .justify_between()
                .child(self.t("style.pack.examplesTitle"))
                .child(self.button(
                    "add-example",
                    self.t("style.pack.addExample"),
                    cx,
                    |view, window, cx| {
                        if let Some(editor) = view.style_editor.as_mut() {
                            editor.examples.push((
                                cx.new(|cx| InputState::new(window, cx).auto_grow(2, 8)),
                                cx.new(|cx| InputState::new(window, cx).auto_grow(2, 8)),
                            ));
                            cx.notify();
                        }
                    },
                )),
        );
        for (i, (input, output)) in editor.examples.iter().enumerate() {
            panel = panel.child(
                self.row()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.label(self.t("style.pack.exampleInput")))
                            .child(Input::new(input)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.label(self.t("style.pack.exampleOutput")))
                            .child(Input::new(output)),
                    )
                    .child(self.icon_button(
                        ("example-delete", i),
                        "trash",
                        self.t("common.delete"),
                        cx,
                        move |view, _, cx| {
                            if let Some(editor) =
                                view.style_editor.as_mut().filter(|e| i < e.examples.len())
                            {
                                editor.examples.remove(i);
                                if i < editor.original.examples.len() {
                                    editor.original.examples.remove(i);
                                }
                                cx.notify();
                            }
                        },
                    )),
            );
        }
        panel.child(
            self.button(
                "save-style-end",
                self.t("style.pack.save"),
                cx,
                |view, _, cx| view.save_pack(cx),
            )
            .bg(self.colors.ink)
            .text_color(self.colors.surface),
        )
    }

    fn import_pack(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.t("style.pack.importZip").into()),
        });
        let backend = self.backend.clone();
        self.perform(cx, async move {
            if let Some(path) = paths.await??.and_then(|files| files.into_iter().next()) {
                backend.import_style_pack_path(&path)?;
            }
            Ok(())
        });
    }

    fn export_pack(&mut self, id: String, market: bool, cx: &mut Context<Self>) {
        let name = format!("{}.zip", id.replace(['/', '\\', ':'], "-"));
        let config = self.backend.config();
        let directory = config.home_dir.as_deref().unwrap_or(&config.data_dir);
        let save = cx.prompt_for_new_path(directory, Some(&name));
        let backend = self.backend.clone();
        self.perform(cx, async move {
            if let Some(path) = save.await?? {
                if market {
                    let bytes = backend.services().marketplace.download_archive(id).await?;
                    std::fs::write(path, bytes)?;
                } else {
                    backend.export_style_pack_path(&id, &path)?;
                }
            }
            Ok(())
        });
    }

    pub(super) fn styles(&self, cx: &Context<Self>) -> Div {
        match self.page {
            Page::Marketplace => return self.marketplace(cx),
            Page::AppStyles => return self.app_styles(cx),
            _ => {}
        }
        if let Some(editor) = &self.style_editor {
            return self.pack_editor(editor, cx);
        }
        let mut bar = self.row();
        for (key, selection) in [("dictationTab", false), ("selectionTab", true)] {
            bar = bar.child(
                self.button(
                    key,
                    self.t(&format!("style.pack.{key}")),
                    cx,
                    move |view, _, cx| {
                        view.style_selection = selection;
                        cx.notify();
                    },
                )
                .when(selection == self.style_selection, |b| {
                    b.bg(self.colors.active)
                }),
            );
        }
        bar = bar
            .child(div().flex_1())
            .child(
                self.button(
                    "import-style",
                    self.t("style.pack.importZip"),
                    cx,
                    |view, _, cx| view.import_pack(cx),
                )
                .child(crate::assets::icon("upload")),
            )
            .child(
                self.button(
                    "create-style",
                    self.t("style.pack.addPackTileTitle"),
                    cx,
                    |view, window, cx| {
                        let pack = StylePack {
                            name: view.t("style.pack.newName"),
                            description: view.t("style.pack.newDescription"),
                            ..Default::default()
                        };
                        view.open_pack(pack, window, cx);
                    },
                )
                .bg(self.colors.ink)
                .text_color(self.colors.surface)
                .child(crate::assets::icon("plus")),
            );
        let prefs = self.backend.get_preferences();
        let active = if self.style_selection {
            prefs.selection_polish_style_pack_id
        } else {
            prefs.active_style_pack_id
        };
        let mut grid = div().flex().flex_wrap().mx(-px(6.));
        for (i, pack) in self.data.packs.iter().enumerate() {
            let is_current = pack.id == active;
            let builtin = pack.kind == StylePackKind::Builtin;
            let edit = pack.id.clone();
            let activate = edit.clone();
            let export = edit.clone();
            let remove = edit.clone();
            let mut tools = self
                .row()
                .child(
                    self.button(
                        ("set-pack", i),
                        self.t(if is_current {
                            "style.pack.current"
                        } else if self.style_selection {
                            "style.pack.useForSelection"
                        } else {
                            "style.pack.activate"
                        }),
                        cx,
                        move |view, _, cx| {
                            let id = activate.clone();
                            if view.style_selection {
                                view.update_setting(cx, move |p| {
                                    p.selection_polish_style_pack_id = id
                                });
                            } else {
                                let backend = view.backend.clone();
                                view.perform(cx, async move {
                                    backend.activate_style_pack(&id)?;
                                    Ok(())
                                });
                            }
                        },
                    )
                    .when(is_current, |b| b.text_color(self.colors.accent)),
                )
                .child(div().flex_1())
                .child(self.icon_button(
                    ("pack-edit", i),
                    "pencil",
                    self.t("style.pack.edit"),
                    cx,
                    move |view, window, cx| {
                        if let Some(pack) = view.data.packs.iter().find(|p| p.id == edit).cloned() {
                            view.open_pack(pack, window, cx);
                        }
                    },
                ))
                .child(self.icon_button(
                    ("pack-export", i),
                    "download",
                    self.t("style.pack.exportZip"),
                    cx,
                    move |view, _, cx| view.export_pack(export.clone(), false, cx),
                ));
            let key = if builtin {
                "style.pack.resetBuiltin"
            } else {
                "style.pack.deleteImported"
            };
            tools = tools.child(self.icon_button(
                ("pack-remove", i),
                if builtin { "refresh" } else { "trash" },
                self.t(key),
                cx,
                move |view, window, cx| {
                    let answer = window.prompt(
                        gpui::PromptLevel::Warning,
                        &view.t(key),
                        Some(&view.t(if builtin {
                            "style.pack.resetBuiltinScope"
                        } else {
                            "style.pack.deleteLocalScope"
                        })),
                        &[
                            gpui::PromptButton::ok(view.t("common.confirmAction")),
                            gpui::PromptButton::cancel(view.t("common.cancel")),
                        ],
                        cx,
                    );
                    let id = remove.clone();
                    let backend = view.backend.clone();
                    view.perform(cx, async move {
                        if answer.await? == 0 {
                            if builtin {
                                backend.reset_builtin_style_pack(&id)?;
                            } else {
                                backend.remove_style_pack(&id)?;
                            }
                        }
                        Ok(())
                    });
                },
            ));
            grid = grid.child(
                div().w(gpui::relative(0.5)).p(px(6.)).child(
                    self.card()
                        .h_full()
                        .child(
                            self.row()
                                .child(
                                    div()
                                        .flex_1()
                                        .truncate()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(pack.name.clone()),
                                )
                                .child(self.label(self.t(if builtin {
                                    "style.pack.builtin"
                                } else {
                                    "style.pack.imported"
                                }))),
                        )
                        .child(
                            self.label(pack.description.clone())
                                .min_h(px(38. * self.scale())),
                        )
                        .child(div().flex_1())
                        .child(tools),
                ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(bar)
            .child(self.label(self.t(if self.style_selection {
                "style.pack.selectionListDesc"
            } else {
                "style.pack.listDesc"
            })))
            .child(grid)
    }
    fn app_styles(&self, cx: &Context<Self>) -> Div {
        let mut panel = div().flex().flex_col().gap_3();
        let Some(routing) = self.data.routing.as_ref() else {
            return panel;
        };
        let query = self.input.read(cx).value().to_lowercase();
        let categories = self.detail != Some("apps");
        let mut toolbar = self.row();
        for (key, mode) in [
            ("appStyles.byCategory", None),
            ("appStyles.byApp", Some("apps")),
        ] {
            toolbar = toolbar.child(
                self.button(key, self.t(key), cx, move |view, _, cx| {
                    view.detail = mode;
                    cx.notify();
                })
                .when(self.detail == mode, |b| b.bg(self.colors.active)),
            );
        }
        panel = panel.child(
            toolbar
                .child(
                    div().flex_1().child(
                        Input::new(&self.input)
                            .prefix(crate::assets::icon("search"))
                            .cleanable(true),
                    ),
                )
                .child(self.icon_button(
                    "catalog-refresh",
                    "refresh",
                    self.t("common.refresh"),
                    cx,
                    |view, _, cx| {
                        let backend = view.backend.clone();
                        view.perform(cx, async move {
                            backend.refresh_app_style_catalog().await?;
                            Ok(())
                        });
                    },
                )),
        );
        let rows: Vec<_> = if categories {
            routing
                .catalog
                .categories
                .iter()
                .map(|cat| (&cat.id, &cat.name, routing.categories.get(&cat.id)))
                .collect()
        } else {
            routing
                .apps
                .iter()
                .map(|app| (&app.app.id, &app.app.name, app.style_pack_id.as_ref()))
                .collect()
        };
        for (index, (id, name, assigned)) in rows.iter().enumerate() {
            if !name.to_lowercase().contains(&query) {
                continue;
            }
            let mut choices = self.row().flex_wrap();
            for (i, pack) in std::iter::once(None)
                .chain(self.data.packs.iter().filter(|p| p.enabled).map(Some))
                .enumerate()
            {
                let current = *assigned == pack.map(|p| &p.id);
                let assignment = pack.map(|p| p.id.clone());
                let label = pack.map(|p| p.name.clone()).unwrap_or_else(|| {
                    self.t(if categories {
                        "appStyles.useCurrent"
                    } else {
                        "appStyles.inherit"
                    })
                });
                let target = (*id).clone();
                choices = choices.child(
                    self.button(
                        ("assign-style", index * (self.data.packs.len() + 1) + i),
                        label,
                        cx,
                        move |view, _, cx| {
                            let backend = view.backend.clone();
                            let style_pack_id = assignment.clone();
                            let change = if categories {
                                AppStyleAssignment::Category {
                                    category: target.clone(),
                                    style_pack_id,
                                }
                            } else {
                                AppStyleAssignment::App {
                                    app_id: target.clone(),
                                    style_pack_id,
                                }
                            };
                            view.perform(cx, async move {
                                backend.set_app_style_assignment(change)?;
                                Ok(())
                            });
                        },
                    )
                    .when(current, |b| {
                        b.bg(self.colors.active).text_color(self.colors.accent)
                    }),
                );
            }
            panel = panel.child(
                self.card()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child((*name).clone()),
                    )
                    .child(choices),
            );
        }
        if rows.is_empty() {
            panel = panel.child(self.label(self.t("appStyles.empty")));
        }
        panel
    }

    fn marketplace(&self, cx: &Context<Self>) -> Div {
        let mut toolbar = self.row().child(
            div().flex_1().child(
                Input::new(&self.input)
                    .prefix(crate::assets::icon("search"))
                    .cleanable(true),
            ),
        );
        for (key, newest) in [
            ("marketplace.sortPopular", false),
            ("marketplace.sortNew", true),
        ] {
            toolbar = toolbar.child(
                self.button(key, self.t(key), cx, move |view, _, cx| {
                    view.market_newest = newest;
                    view.reload(cx);
                })
                .when(self.market_newest == newest, |b| b.bg(self.colors.active)),
            );
        }
        let mut panel = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(toolbar.child(self.icon_button(
                "refresh-market",
                "refresh",
                self.t("marketplace.refreshBtn"),
                cx,
                |view, _, cx| view.reload(cx),
            )));
        if self.data.marketplace.is_empty() && !self.loading && self.notice.is_none() {
            panel = panel.child(
                self.card()
                    .child(self.t("marketplace.empty"))
                    .child(self.label(self.t("marketplace.emptyHint"))),
            );
        }
        for (index, item) in self.data.marketplace.iter().enumerate() {
            let like = item.id.clone();
            let download = like.clone();
            let install = like.clone();
            panel = panel.child(
                self.card()
                    .child(
                        self.row()
                            .child(
                                div()
                                    .flex_1()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(item.name.clone()),
                            )
                            .child(
                                self.label(format!("@{}  ·  v{}", item.author_login, item.version)),
                            ),
                    )
                    .child(self.label(item.description.clone()))
                    .child(
                        self.row()
                            .child(self.button(
                                ("like", index),
                                format!("{}  {}", self.t("marketplace.likeBtn"), item.like_count),
                                cx,
                                move |view, _, cx| {
                                    let id = like.clone();
                                    let backend = view.backend.clone();
                                    view.perform(cx, async move {
                                        backend.services().marketplace.toggle_like(id).await?;
                                        Ok(())
                                    });
                                },
                            ))
                            .child(self.label(format!("↓ {}", item.download_count)))
                            .child(div().flex_1())
                            .child(self.button(
                                ("download", index),
                                self.t("marketplace.downloadZipBtn"),
                                cx,
                                move |view, _, cx| view.export_pack(download.clone(), true, cx),
                            ))
                            .child(
                                self.button(
                                    ("install", index),
                                    self.t("marketplace.installBtn"),
                                    cx,
                                    move |view, _, cx| {
                                        let id = install.clone();
                                        let backend = view.backend.clone();
                                        view.perform(cx, async move {
                                            backend.services().marketplace.install(id).await?;
                                            Ok(())
                                        });
                                    },
                                )
                                .bg(self.colors.ink)
                                .text_color(self.colors.surface),
                            ),
                    ),
            );
        }
        panel
    }
}
