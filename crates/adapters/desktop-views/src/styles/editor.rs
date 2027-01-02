use super::*;

#[derive(Clone, Copy)]
enum AfterSave {
    Save,
    Export,
    Publish,
}
pub(super) struct Revert {
    pack: StylePack,
    tags: String,
    expires: MonotonicTick,
    generation: u64,
    revision: Revision,
}
impl Desktop {
    fn revert_style(&mut self) {
        let Some((revision, true)) = self.style_session() else {
            return;
        };
        let Some(pack) = self.styles.draft.take() else {
            return;
        };
        self.styles.generation = self.new_id();
        self.styles.undo = Some(Revert {
            pack,
            tags: std::mem::take(&mut self.styles.tags),
            generation: self.styles.generation,
            revision,
            expires: MonotonicTick(self.env.uptime.0.saturating_add(4_000_000_000)),
        });
        self.styles.export_offer = None;
        self.styles.draft = self.styles.original.clone();
        if let Some(pack) = &self.styles.draft {
            self.styles.tags = pack.metadata.tags.join(", ")
        }
        self.queue_preview(true)
    }
    fn show_undo(&self, u: &Ui) -> Option<Control> {
        let undo = self.styles.undo.as_ref()?;
        let generation = undo.generation;
        if undo.expires <= self.env.uptime
            || self.styles.revision != Some(undo.revision)
            || self.library.as_ref()?.revision != undo.revision
        {
            return None;
        }
        let button = u.tap(
            ("revert", generation),
            u.t("desktop.undo"),
            Kind::Button(Button::Secondary),
            move |d| {
                if generation != d.styles.generation {
                    return;
                }
                if let Some(undo) = d.styles.undo.take()
                    && undo.expires > d.env.uptime
                    && d.library
                        .as_ref()
                        .is_some_and(|l| l.revision == undo.revision)
                {
                    d.styles.generation = d.new_id();
                    d.styles.draft = Some(undo.pack);
                    d.styles.tags = undo.tags;
                    d.queue_preview(true);
                }
            },
        );
        Some(
            u.row(vec![u.hint("desktop.draftReverted").grow(), button])
                .pad(6., 10.)
                .fill(u.p.subtle)
                .round(12.),
        )
    }
    pub(crate) fn style_session(&self) -> Option<(Revision, bool)> {
        self.styles
            .revision
            .map(|revision| (revision, self.styles.draft != self.styles.original))
    }
    pub(crate) fn style_submitting(&self) -> bool {
        self.styles.saving
    }
    pub(crate) fn clear_style_editor(&mut self) {
        self.modal = None;
        self.styles.revision = None;
        self.styles.original = None;
        self.styles.undo = None;
        self.styles.preview = Default::default();
        self.styles.draft = None;
        self.styles.tags.clear();
        self.styles.export_offer = None;
        self.styles.saving = false;
    }
    fn request_style_export(&mut self) {
        if self.styles.saving {
            return;
        }
        if self.styles.draft == self.styles.original {
            if let Some(style) = &self.styles.original {
                self.export_style(style.id)
            }
            return;
        }
        self.styles.export_offer = Some((
            self.styles.generation,
            MonotonicTick(self.env.uptime.0.saturating_add(4_000_000_000)),
        ));
    }
    fn export_offer(&self, u: &Ui, revision: Revision) -> Option<Control> {
        let (generation, until) = self.styles.export_offer?;
        if self.styles.generation != generation || self.env.uptime >= until {
            return None;
        }
        let dismiss = u.icon(
            ("dismiss-export", generation),
            "common.close",
            "close",
            |d| d.styles.export_offer = None,
        );
        let save = u.tap(
            ("export-saved", generation),
            u.t("desktop.saveAndExport"),
            Kind::Button(Button::Secondary),
            move |d| {
                if d.styles.generation == generation
                    && d.styles.export_offer == Some((generation, until))
                    && d.env.uptime < until
                {
                    d.finish_style(revision, AfterSave::Export)
                }
            },
        );
        Some(
            u.row(vec![
                u.text(
                    u.t("style.pack.exportDirtyFirst"),
                    13.,
                    Weight::Medium,
                    u.p.text,
                )
                .grow(),
                save,
                dismiss,
            ])
            .gap(8.)
            .pad(6., 10.)
            .fill(u.p.subtle)
            .round(12.),
        )
    }
    fn finish_style(&mut self, revision: Revision, then: AfterSave) {
        if self.styles.saving {
            return;
        }
        self.styles.export_offer = None;
        let Some(mut pack) = self.styles.draft.clone() else {
            return;
        };
        let generation = self.styles.generation;
        let dirty = self.styles.original.as_ref() != Some(&pack);
        if dirty && pack.builtin {
            pack.id = StyleId(self.library_id(|lib, id| lib.styles.iter().any(|v| v.id.0 == id)));
            pack.builtin = false;
        }
        let id = pack.id;
        let finish = move |d: &mut Self| {
            if d.styles.generation != generation || d.styles.draft.is_none() {
                return;
            }
            match then {
                AfterSave::Save => d.notice("style.pack.saveSuccess"),
                AfterSave::Export => d.export_style(id),
                AfterSave::Publish => {
                    d.clear_style_editor();
                    d.publish_dialog(Some(id), None)
                }
            }
        };
        if !dirty {
            return finish(self);
        }
        self.styles.saving = true;
        self.start_tracked(
            Command::Knowledge(KnowledgeCommand::Update(KnowledgeCommit {
                expected_revision: revision,
                changes: vec![KnowledgeChange::SaveStyle(pack)],
            })),
            move |d| {
                if d.styles.generation == generation {
                    d.styles.saving = false
                }
            },
            |_, _| {},
            move |d, _, result| {
                if d.styles.generation != generation {
                    return;
                }
                match result {
                    Err(err) => {
                        d.styles.saving = false;
                        d.operation_error(err)
                    }
                    Ok(_) => d.receipt_snapshot(SnapshotRequest::Knowledge, move |d, view| {
                        if generation != d.styles.generation {
                            return;
                        }
                        d.styles.saving = false;
                        let Some(Projection::Knowledge(stored)) = view else {
                            return;
                        };
                        let Some(saved) = stored.styles.iter().find(|p| p.id == id) else {
                            d.error("desktop.styleChanged");
                            return;
                        };
                        if stored.revision <= revision
                            || d.library
                                .as_ref()
                                .is_some_and(|lib| lib.revision > stored.revision)
                        {
                            d.error("desktop.styleChanged");
                            return;
                        }
                        d.update_library(stored);
                        d.styles.original = Some(saved.clone());
                        d.styles.draft = Some(saved.clone());
                        d.styles.tags = saved.metadata.tags.join(", ");
                        d.styles.generation = d.new_id();
                        d.styles.revision = Some(stored.revision);
                        d.styles.creating = false;
                        d.styles.undo = None;
                        d.queue_preview(true);
                        d.show_style_editor(stored.revision);
                        match then {
                            AfterSave::Save => d.notice("style.pack.saveSuccess"),
                            AfterSave::Export => d.export_style(id),
                            AfterSave::Publish => {
                                d.clear_style_editor();
                                d.publish_dialog(Some(id), None)
                            }
                        }
                    }),
                }
            },
        )
    }
    pub(crate) fn edit_style(&mut self, id: Option<StyleId>) {
        self.styles.generation = self.new_id();
        self.styles.saving = false;
        let Some(lib) = self.library.as_ref() else {
            return;
        };
        let revision = lib.revision;
        self.styles.revision = Some(revision);
        let existing = lib.styles.iter().find(|s| Some(s.id) == id).cloned();
        self.styles.creating = existing.is_none();
        self.styles.draft = Some(existing.unwrap_or_else(|| StylePack {
            metadata: Default::default(),
            id: StyleId(self.library_id(|lib, id| lib.styles.iter().any(|s| s.id.0 == id))),
            builtin: false,
            document: StyleDocument {
                selection_prompt: None,
                name: String::new(),
                description: String::new(),
                instruction: String::new(),
                examples: vec![],
                output_language: None,
            },
        }));
        self.styles.tags = self
            .styles
            .draft
            .as_ref()
            .map(|p| p.metadata.tags.join(", "))
            .unwrap_or_default();
        self.styles.original = self.styles.draft.clone();
        self.styles.undo = None;
        self.queue_preview(true);
        self.show_style_editor(revision)
    }
    pub(crate) fn show_style_editor(&mut self, revision: Revision) {
        self.styles.export_offer = None;
        let selection = self.styles.selection;
        self.dialog_with_cancel(
            "style.pack.editorTitle",
            move |d, u| {
                let Some(pack) = d.styles.draft.as_ref() else {
                    return vec![];
                };
                let style = pack.id;
                let mut fields = vec![
                    u.hint(if selection {
                        "style.pack.selectionPromptEditorDesc"
                    } else {
                        "style.pack.dictationPromptEditorDesc"
                    }),
                    u.field("style.pack.fieldName", &pack.document.name, |d, v| {
                        d.change_draft(|p| p.document.name = v)
                    }),
                    u.field(
                        "style.pack.fieldDescription",
                        &pack.document.description,
                        |d, v| d.change_draft(|p| p.document.description = v),
                    ),
                ];
                if selection {
                    fields.push(
                        u.editor(
                            "selection-prompt",
                            "style.pack.selectionPromptHint",
                            pack.document
                                .selection_prompt
                                .as_deref()
                                .unwrap_or_default(),
                            Field::Multi(8),
                            |d, v| d.change_draft(|p| p.document.selection_prompt = Some(v)),
                        ),
                    );
                }
                fields.push(u.editor(
                    "instruction",
                    "style.pack.dictationPromptHint",
                    &pack.document.instruction,
                    Field::Multi(8),
                    |d, v| d.change_draft(|p| p.document.instruction = v),
                ));
                fields.push(u.picker(
                    "style.pack.outputLanguage",
                    u.language_choices("settings.language.followSystem"),
                    &pack.document.output_language,
                    |d, v| d.change_draft(|p| p.document.output_language = v),
                ));
                if !selection {
                    fields.push(d.runtime_helpers(u));
                }
                fields.push(u.heading("style.pack.metaTitle"));
                let mut metadata = Vec::new();
                fields.push(u.field("style.pack.fieldTags", &d.styles.tags, |d, value| {
                    d.styles.tags = value.clone();
                    d.change_draft(|p| {
                        p.metadata.tags = value
                            .split(',')
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .collect()
                    });
                }));
                for (key, field) in [
                    ("style.pack.fieldAuthor", 0),
                    ("style.pack.fieldVersion", 1),
                    ("style.pack.fieldModel", 2),
                    ("style.pack.fieldCompatibility", 3),
                ] {
                    let value = match field {
                        0 => &pack.metadata.author,
                        1 => &pack.metadata.version,
                        2 => &pack.metadata.recommended_model,
                        _ => &pack.metadata.compatible_app_version,
                    };
                    metadata.push(u.field(
                        key,
                        value.as_deref().unwrap_or_default(),
                        move |d, v| {
                            d.change_draft(|p| {
                                let slot = match field {
                                    0 => &mut p.metadata.author,
                                    1 => &mut p.metadata.version,
                                    2 => &mut p.metadata.recommended_model,
                                    _ => &mut p.metadata.compatible_app_version,
                                };
                                *slot = (!v.is_empty()).then_some(v);
                            })
                        },
                    ));
                }
                while !metadata.is_empty() {
                    let group = if u.env.width < 738. { 1 } else { 2 };
                    let cells = metadata
                        .drain(..group.min(metadata.len()))
                        .map(BoxStyle::grow)
                        .collect();
                    fields.push(u.row(cells).gap(12.).align(Align::Start));
                }
                fields.push(u.hint("style.pack.fieldModelHint"));
                fields.push(
                    u.editor(
                        "voice-edit-prompt",
                        "style.pack.voiceEditPromptTitle",
                        pack.metadata
                            .voice_edit_prompt
                            .as_deref()
                            .unwrap_or_default(),
                        Field::Multi(4),
                        |d, v| {
                            d.change_draft(|p| {
                                p.metadata.voice_edit_prompt = (!v.is_empty()).then_some(v)
                            })
                        },
                    ),
                );
                fields.push(u.hint("style.pack.voiceEditPromptHint"));
                fields.push(u.heading("style.pack.examplesTitle"));
                for (index, example) in pack.document.examples.iter().enumerate() {
                    let label = u.fmt(
                        "style.pack.exampleTitlePlaceholder",
                        &[("index", (index + 1).to_string())],
                    );
                    let title = pack
                        .metadata
                        .example_titles
                        .get(index)
                        .and_then(|v| v.as_deref())
                        .unwrap_or_default();
                    fields.push(u.live(
                        ("example-title", index),
                        &label,
                        Kind::TextInput {
                            value: title.into(),
                            placeholder: label.clone(),
                        },
                        move |d, event| {
                            if let Intent::Edit(_, value) = event {
                                d.change_draft(|p| {
                                    p.metadata
                                        .example_titles
                                        .resize(p.document.examples.len(), None);
                                    if let Some(slot) = p.metadata.example_titles.get_mut(index) {
                                        *slot = (!value.is_empty()).then_some(value)
                                    }
                                })
                            }
                        },
                    ));
                    fields.push(u.row(vec![
                            u.editor(
                                ("from", index),
                                "style.pack.exampleInput",
                                &example.input,
                                Field::Multi(3),
                                move |d, v| {
                                    d.change_draft(|p| {
                                        if let Some(e) = p.document.examples.get_mut(index) {
                                            e.input = v
                                        }
                                    })
                                },
                            )
                            .grow(),
                            u.editor(
                                ("to", index),
                                "style.pack.exampleOutput",
                                &example.output,
                                Field::Multi(3),
                                move |d, v| {
                                    d.change_draft(|p| {
                                        if let Some(e) = p.document.examples.get_mut(index) {
                                            e.output = v
                                        }
                                    })
                                },
                            )
                            .grow(),
                            u.icon(("delete", index), "common.delete", "trash", move |d| {
                                d.change_draft(|p| {
                                    p.document.examples.remove(index);
                                    if index < p.metadata.example_titles.len() {
                                        p.metadata.example_titles.remove(index);
                                    }
                                })
                            }),
                        ]));
                }
                fields.push(u.button("style.pack.addExample", Button::Ghost, |d| {
                    d.change_draft(|p| {
                        p.document.examples.push(StyleExample {
                            input: String::new(),
                            output: String::new(),
                        })
                    })
                }));
                if !d.styles.creating {
                    let mut actions = vec![
                        u.button("style.pack.exportZip", Button::Ghost, move |d| {
                            d.request_style_export()
                        })
                        .active_if(!d.styles.saving),
                        u.button("style.pack.publishMarketplace", Button::Ghost, move |d| {
                            d.finish_style(revision, AfterSave::Publish)
                        })
                        .active_if(!d.styles.saving),
                        u.button("style.pack.revert", Button::Secondary, Self::revert_style)
                            .active_if(d.styles.draft != d.styles.original),
                    ];
                    if !pack.builtin {
                        let pack_name = pack.document.name.clone();
                        actions.push(u.button(
                            "style.pack.deleteImported",
                            Button::Destructive,
                            move |d| {
                                d.confirm_with(
                                    "style.pack.deleteImported",
                                    "style.pack.deleteLocalScope",
                                    vec![("name", pack_name.clone())],
                                    move |d| {
                                        d.clear_style_editor();
                                        d.library_change(
                                            revision,
                                            vec![KnowledgeChange::DeleteStyle(style)],
                                        )
                                    },
                                );
                                if let Some(dialog) = &mut d.modal {
                                    dialog.cancel =
                                        std::rc::Rc::new(move |d| d.show_style_editor(revision));
                                }
                            },
                        ))
                    }
                    fields.push(u.row(actions).wrap());
                }
                let dock = u.footer(vec![
                    u.button(
                        "style.pack.closeEditor",
                        Button::Ghost,
                        Desktop::cancel_dialog,
                    ),
                    u.button(
                        if pack.builtin {
                            "style.pack.saveCopy"
                        } else {
                            "style.pack.save"
                        },
                        Button::Primary,
                        move |d| d.finish_style(revision, AfterSave::Save),
                    )
                    .active_if(
                        !d.styles.saving
                            && !pack.document.name.is_empty()
                            && d.styles.original.as_ref() != Some(pack),
                    ),
                ]);
                let header = u.row(vec![
                    u.icon(
                        "back-editor",
                        "modal.back",
                        "chevLeft",
                        Desktop::cancel_dialog,
                    ),
                    u.title("style.pack.editorTitle").grow(),
                    u.icon(
                        "close-style",
                        "common.close",
                        "close",
                        Desktop::cancel_dialog,
                    ),
                ]);
                let mut body = vec![
                    header,
                    u.divider(),
                    u.col(fields).gap(12.).scroll("style-fields"),
                    u.divider(),
                ];
                body.extend(d.export_offer(u, revision));
                body.extend(d.show_undo(u));
                body.push(dock);
                vec![
                    u.col(body)
                        .grow()
                        .pad(16., 16.)
                        .active_if(!d.styles.saving)
                        .style(|l| {
                            if u.env.platform == crate::Platform::MacOS && u.env.width < 850. {
                                l.padding[0] = 38.
                            }
                        }),
                ]
            },
            Self::request_editor_close,
        );
        self.present_as(if self.env.width < 850. {
            DialogStyle::Pane
        } else {
            DialogStyle::Drawer { width: 760. }
        });
    }
    fn change_draft(&mut self, edit: impl FnOnce(&mut StylePack)) {
        if self.styles.saving {
            return;
        }
        self.styles.export_offer = None;
        self.styles.generation = self.new_id();
        self.styles.undo = None;
        if let Some(draft) = self.styles.draft.as_mut() {
            let prompt = draft.document.instruction.clone();
            let language = draft.document.output_language.clone();
            edit(draft);
            if draft.document.instruction != prompt || draft.document.output_language != language {
                self.queue_preview(false)
            }
        }
    }
}
