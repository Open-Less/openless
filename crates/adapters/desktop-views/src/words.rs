use crate::{Desktop, Effect, Picker, ui::*};
use openless_facade::{knowledge::*, *};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Words {
    search: String,
    filter: u8,
    selecting: bool,
    selected: BTreeSet<u64>,
    group: Option<VocabularyPresetId>,
    draft: Option<VocabularyEntry>,
    preset: Option<VocabularyPreset>,
    text: String,
    pronunciation: String,
    preset_name: String,
    revision: Option<Revision>,
    rule: Option<CorrectionRule>,
    pattern: String,
    replacement: String,
    regex: bool,
    learned_only: bool,
    dismissed: BTreeSet<u64>,
    pending: BTreeSet<u64>,
    failed: Option<SuggestionId>,
}
impl Desktop {
    pub(super) fn library_change(&mut self, revision: Revision, changes: Vec<KnowledgeChange>) {
        self.command(Command::Knowledge(KnowledgeCommand::Update(
            KnowledgeCommit {
                expected_revision: revision,
                changes,
            },
        )))
    }
    pub(super) fn library_id(&mut self, used: impl Fn(&KnowledgeState, u64) -> bool) -> u64 {
        loop {
            let id = self.new_id();
            if !self.library.as_ref().is_some_and(|state| used(state, id)) {
                return id;
            }
        }
    }
    pub(super) fn suggestions(
        &self,
        u: &Ui,
        record: Option<RecordId>,
        corrections: bool,
    ) -> Vec<Control> {
        let Some(lib) = &self.library else {
            return vec![];
        };
        let revision = lib.revision;
        lib.suggestions
            .iter()
            .filter(|s| {
                if let Some(id) = record {
                    s.record == Some(id)
                } else {
                    match &s.change {
                        SuggestedChange::Vocabulary { term, .. } => {
                            !corrections
                                && self.words.filter != 2
                                && self.words.group.is_none()
                                && term
                                    .to_lowercase()
                                    .contains(&self.words.search.to_lowercase())
                        }
                        SuggestedChange::Correction { .. } => corrections,
                    }
                }
            })
            .map(|item| {
                let id = item.id;
                let mut fields = match &item.change {
                    SuggestedChange::Vocabulary { term, .. } => vec![u.document(term).grow()],
                    SuggestedChange::Correction {
                        original,
                        replacement,
                        ..
                    } => vec![u.document(original), u.document(replacement).grow()],
                };
                for (accept, key, icon) in [
                    (true, "vocabCard.accept", "check"),
                    (false, "vocabCard.reject", "close"),
                ] {
                    fields.push(
                        u.icon(
                            ("suggestion", revision.0, id.0, accept),
                            key,
                            icon,
                            move |d| d.review_offer(id, revision, accept),
                        )
                        .active_if(!self.words.pending.contains(&id.0)),
                    )
                }
                u.row(fields).pad(8., 12.).fill(u.p.card).round(12.)
            })
            .collect()
    }
    fn review_offer(&mut self, id: SuggestionId, revision: Revision, accept: bool) {
        if !self
            .library
            .as_ref()
            .is_some_and(|l| l.revision == revision && l.suggestions.iter().any(|s| s.id == id))
            || !self.words.pending.insert(id.0)
        {
            return;
        }
        self.words.failed = None;
        self.start_tracked(
            Command::Knowledge(KnowledgeCommand::ReviewSuggestion {
                expected_revision: revision,
                suggestion: id,
                accept,
            }),
            move |d| {
                d.words.pending.remove(&id.0);
                d.words.failed = Some(id);
            },
            |_, _| {},
            move |d, _, result| {
                d.words.pending.remove(&id.0);
                if let Err(error) = result {
                    d.words.failed = Some(id);
                    d.operation_error(error)
                } else {
                    d.words.dismissed.insert(id.0);
                }
            },
        )
    }
    pub(crate) fn dismiss_suggestions(&mut self) {
        if let Some(lib) = &self.library {
            self.words.dismissed.extend(
                lib.suggestions
                    .iter()
                    .filter(|s| s.record.is_none())
                    .map(|s| s.id.0),
            )
        }
    }
    pub(crate) fn update_library(&mut self, next: &KnowledgeState) {
        self.words
            .dismissed
            .retain(|id| next.suggestions.iter().any(|s| s.id.0 == *id));
        self.library = Some(next.clone())
    }
    pub(crate) fn suggestion_card(&self, u: &Ui) -> Option<crate::Overlay> {
        if !matches!(self.lifecycle, lifecycle::LifecycleState::Running { .. })
            || self.guide.active()
        {
            return None;
        }
        let lib = self.library.as_ref()?;
        let rev = lib.revision;
        let mut rows = vec![];
        let mut failed = false;
        let dark = u.theme == Theme::Dark;
        let (base, ink, secondary) = if dark {
            (0x1b222c, 0xf4f7fb, 0x26313f)
        } else {
            (0xfafafa, 0x2a2a2d, u.p.surface)
        };
        for item in lib
            .suggestions
            .iter()
            .filter(|s| s.record.is_none() && !self.words.dismissed.contains(&s.id.0))
        {
            let id = item.id;
            failed |= self.words.failed == Some(id);
            let word = |label: &str| {
                u.text(label, 12.5, Weight::Medium, ink)
                    .typography(|t| t.truncate = true)
                    .grow()
            };
            let change = match &item.change {
                SuggestedChange::Vocabulary { term, .. } => word(term).tooltip(term.clone()),
                SuggestedChange::Correction {
                    original,
                    replacement,
                    ..
                } => u
                    .row(vec![
                        word(original).style(|l| l.opacity = 0.46),
                        u.text("→", 12., Weight::Regular, u.p.muted),
                        word(replacement),
                    ])
                    .grow()
                    .tooltip(format!("{original} → {replacement}")),
            };
            let mut children = vec![change];
            for (accept, label, icon) in [
                (true, "vocabCard.accept", "check"),
                (false, "vocabCard.reject", "close"),
            ] {
                let glyph = u.glyph(icon, 13., if accept { base } else { ink });
                children.push(
                    u.tap(
                        ("offer", rev.0, id.0, accept),
                        u.t(label),
                        Kind::ActionGroup(Axis::Row, vec![glyph]),
                        move |d| d.review_offer(id, rev, accept),
                    )
                    .size(28., 28.)
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .round(14.)
                    .tooltip(u.t(label))
                    .fill(if accept { ink } else { secondary })
                    .active_if(self.words.pending.is_empty()),
                );
            }
            rows.push(u.row(children).height(28.).gap(8.));
        }
        if rows.is_empty() {
            return None;
        }
        let ([w, h], factor) = u
            .env
            .resources
            .suggestion_space()
            .unwrap_or(([u.env.width, u.env.height], 1.));
        let scale = openless_desktop_ui_kit::Scale::new(factor);
        let width = scale.points(320.).min(w - 12.).max(140.);
        let height = scale.points(72. + 36. * rows.len().min(2) as f32).min(h);
        let title = if failed {
            "desktop.saveFailed"
        } else {
            "historyLearning.observed"
        };
        let heading = u.text(
            u.t(title),
            11.,
            Weight::Regular,
            if failed { u.p.red } else { u.p.muted },
        );
        let card = u
            .col(vec![heading, u.col(rows).gap(8.).scroll("suggestions")])
            .gap(10.)
            .grow()
            .pad(14., 16.)
            .fill(base)
            .round(18.)
            .style(|l| {
                l.border = true;
                l.shadow = true
            });
        u.dismiss(0, Self::dismiss_suggestions);
        let mut overlay = u.overlay(card, [width.ceil(), height.ceil()], false);
        overlay.scene.scale = scale;
        Some(overlay)
    }
    pub(super) fn vocabulary(&self, u: &Ui) -> Control {
        let Some(lib) = &self.library else {
            return u.loading();
        };
        let w = &self.words;
        let revision = lib.revision;
        let actions = vec![
            u.button("vocabGroups.import", Button::Secondary, |d| {
                d.import_words(String::new())
            }),
            u.button("vocab.newWord", Button::Primary, |d| d.word_dialog(None)),
        ];
        let mut body = vec![u.header("vocab.title", "vocab.desc", actions)];
        let mut groups = vec![u.button("vocabGroups.create", Button::Secondary, |d| {
            d.group_dialog(None)
        })];
        let mut choices = vec![(None, u.t("vocabGroups.default"))];
        choices.extend(
            lib.vocabulary_presets
                .iter()
                .map(|p| (Some(p.id), p.name.clone())),
        );
        groups.insert(
            0,
            u.picker("vocabGroups.active", choices, &w.group, |d, v| {
                d.words.group = v
            })
            .width(194.)
            .style(|l| l.hide_label = true),
        );
        let active = lib
            .vocabulary_presets
            .iter()
            .find(|p| Some(p.id) == w.group);
        if let Some(group) = active {
            let preset = group.clone();
            let changed = group.clone();
            let group_id = group.id;
            let group_name = group.name.clone();
            groups.push(u.toggle(
                "settings.channels.enabled",
                group.enabled,
                move |d, enabled| {
                    let mut next = changed.clone();
                    next.enabled = enabled;
                    d.library_change(revision, vec![KnowledgeChange::SaveVocabularyPreset(next)]);
                },
            ));
            groups.push(
                u.icon("edit-group", "vocabGroups.edit", "pencil", move |d| {
                    d.group_dialog(Some(preset.clone()))
                }),
            );
            groups.push(
                u.icon("delete-group", "vocabGroups.delete", "trash", move |d| {
                    d.confirm_with(
                        "vocabGroups.delete",
                        "vocabGroups.deleteConfirm",
                        vec![("name", group_name.clone())],
                        move |d| {
                            d.library_change(
                                revision,
                                vec![KnowledgeChange::DeleteVocabularyPreset(group_id)],
                            );
                            d.words.group = None;
                        },
                    )
                }),
            );
        }
        body.push(u.row(groups).wrap());
        let mut filters = vec![
            u.field("vocab.searchPlaceholder", &w.search, |d, v| {
                d.words.search = v
            })
            .grow(),
        ];
        filters.push(
            u.segments(
                [
                    "vocab.filter.all",
                    "vocab.filter.auto",
                    "vocab.filter.manual",
                ]
                .into_iter()
                .enumerate()
                .map(|(index, key)| {
                    u.segment(key, w.filter == index as u8, move |d| {
                        d.words.filter = index as u8
                    })
                })
                .collect(),
            ),
        );
        filters.push(u.button(
            if w.selecting {
                "vocab.doneSelecting"
            } else {
                "vocab.selecting"
            },
            Button::Ghost,
            |d| {
                d.words.selecting = !d.words.selecting;
                d.words.selected.clear();
            },
        ));
        body.push(u.row(filters).wrap());
        let mut list = self.suggestions(u, None, false);
        let term = w.search.to_lowercase();
        let visible = lib
            .vocabulary
            .iter()
            .filter(|v| {
                v.term.to_lowercase().contains(&term)
                    && (w.filter == 0 || (w.filter == 1) == v.learned)
                    && active.is_none_or(|p| p.entries.contains(&v.id))
            })
            .collect::<Vec<_>>();
        if w.selecting {
            let ids = visible.iter().map(|v| v.id.0).collect::<BTreeSet<_>>();
            let delete = w
                .selected
                .iter()
                .map(|id| KnowledgeChange::DeleteVocabulary(VocabularyId(*id)))
                .collect::<Vec<_>>();
            body.push(u.row(vec![
                    u.text(
                        u.count("vocab.selectedCount", delete.len()),
                        13.,
                        Weight::Medium,
                        u.p.ink,
                    )
                    .grow(),
                    u.button("vocab.selectAllVisible", Button::Ghost, move |d| {
                        d.words.selected = ids.clone()
                    }),
                    u.tap(
                        "vocab.deleteSelected",
                        u.count("vocab.deleteSelected", delete.len()),
                        Kind::Button(Button::Destructive),
                        move |d| {
                            let delete = delete.clone();
                            d.confirm_with(
                                "vocab.deleteSelected",
                                "vocab.deleteScope",
                                vec![("count", delete.len().to_string())],
                                move |d| {
                                    d.library_change(revision, delete.clone());
                                    d.words.selected.clear();
                                    d.words.selecting = false;
                                },
                            )
                        },
                    )
                    .active_if(!w.selected.is_empty()),
                ]));
        }
        if visible.is_empty() && list.is_empty() {
            if term.is_empty() && w.filter == 0 {
                list.push(u.empty(
                    "emptyStates.firstUse.vocabTitle",
                    "emptyStates.firstUse.vocabDesc",
                ))
            } else {
                list.push(u.no_results(
                    "emptyStates.noResults.vocabSearchTitle",
                    "emptyStates.noResults.vocabDesc",
                    &w.search,
                ));
                list.push(u.empty_action(u.button(
                    "emptyStates.clearFilters",
                    Button::Secondary,
                    |d| {
                        d.words.search.clear();
                        d.words.filter = 0
                    },
                )));
            }
        }
        let available = u.env.width - 274.;
        let columns = ((available + 10.) / 206.).floor().clamp(1., 5.);
        let cell_width = (available + 10.) / columns - 10.;
        let mut tiles = vec![];
        for entry in visible {
            let id = entry.id;
            let phrase = entry.term.clone();
            let mut row = vec![];
            if w.selecting {
                row.push(
                    u.tap(
                        ("check", id.0),
                        &entry.term,
                        Kind::Toggle(w.selected.contains(&id.0)),
                        move |d| {
                            if !d.words.selected.remove(&id.0) {
                                d.words.selected.insert(id.0);
                            }
                        },
                    )
                    .grow(),
                );
            } else {
                let original = entry.clone();
                let clicked = entry.clone();
                if cell_width >= 232. {
                    row.push(u.glyph(
                        if entry.learned { "sparkle" } else { "feather" },
                        14.,
                        u.p.muted,
                    ));
                }
                row.push(
                    u.tap(
                        ("word", id.0),
                        &entry.term,
                        Kind::ActionGroup(
                            Axis::Row,
                            vec![
                                u.text(
                                    &entry.term,
                                    13.,
                                    Weight::Regular,
                                    if entry.enabled { u.p.ink } else { u.p.muted },
                                )
                                .lines(1)
                                .grow(),
                            ],
                        ),
                        move |d| d.word_dialog(Some(clicked.clone())),
                    )
                    .grow()
                    .height(44.)
                    .align(Align::Center)
                    .tooltip(&entry.term),
                );
                let group = identity(("word-controls", id.0));
                row.push(
                    u.icon(("edit", id.0), "vocab.edit", "pencil", move |d| {
                        d.word_dialog(Some(original.clone()))
                    })
                    .size(26., 26.)
                    .style(|l| l.show_on_hover = Some(group)),
                );
                row.push(
                    u.icon(("delete", id.0), "vocab.removeAria", "trash", move |d| {
                        d.confirm_with(
                            "vocab.deleteWord",
                            "vocabulary.deleteSingleHint",
                            vec![("phrase", phrase.clone())],
                            move |d| {
                                d.library_change(
                                    revision,
                                    vec![KnowledgeChange::DeleteVocabulary(id)],
                                )
                            },
                        )
                    })
                    .size(26., 26.)
                    .style(|l| l.show_on_hover = Some(group)),
                );
            }
            let group = identity(("word-controls", id.0));
            tiles.push(
                u.row(row)
                    .gap(4.)
                    .size(cell_width, 44.)
                    .pad(0., 8.)
                    .round(12.)
                    .fill(u.p.card)
                    .style(|l| {
                        l.hover_group = Some(group);
                        l.hover = Some(u.p.hover)
                    })
                    .tooltip(
                        entry
                            .pronunciation
                            .clone()
                            .unwrap_or_else(|| entry.term.clone()),
                    ),
            )
        }
        list.push(u.row(tiles).gap(9.).wrap().align(Align::Start));
        body.push(u.col(list).gap(4.).scroll("vocabulary"));
        u.col(body)
    }
    pub(crate) fn word_dialog(&mut self, entry: Option<VocabularyEntry>) {
        let editing = entry.is_some();
        self.words.text = entry.as_ref().map(|v| v.term.clone()).unwrap_or_default();
        self.words.pronunciation = entry
            .as_ref()
            .and_then(|v| v.pronunciation.clone())
            .unwrap_or_default();
        self.words.draft = entry;
        self.words.revision = self.library.as_ref().map(|v| v.revision);
        self.dialog(
            if editing {
                "vocab.editTitle"
            } else {
                "vocab.newWordTitle"
            },
            move |d, u| {
                vec![
                    u.field("vocab.newWordInputPlaceholder", &d.words.text, |d, v| {
                        d.words.text = v
                    }),
                    u.field("vocab.pronunciation", &d.words.pronunciation, |d, v| {
                        d.words.pronunciation = v
                    }),
                    u.footer(vec![
                        u.button("common.cancel", Button::Secondary, Desktop::cancel_dialog),
                        u.button(
                            if editing {
                                "vocab.editSave"
                            } else {
                                "common.add"
                            },
                            Button::Primary,
                            |d| d.save_words(false),
                        )
                        .active_if(!d.words.text.trim().is_empty()),
                    ]),
                ]
            },
        )
    }
    pub(super) fn import_words(&mut self, text: String) {
        self.words.text = text;
        self.words.draft = None;
        self.words.revision = self.library.as_ref().map(|v| v.revision);
        self.dialog("vocabGroups.import", |d, u| {
            let mut choices = vec![(None, u.t("vocabGroups.default"))];
            choices.extend(
                d.library
                    .iter()
                    .flat_map(|lib| &lib.vocabulary_presets)
                    .map(|p| (Some(p.id), p.name.clone())),
            );
            vec![
                u.picker("vocabGroups.active", choices, &d.words.group, |d, v| {
                    d.words.group = v
                }),
                u.editor(
                    "import",
                    "vocabGroups.lines",
                    &d.words.text,
                    Field::Multi(8),
                    |d, v| d.words.text = v,
                ),
                u.footer(vec![
                    u.button("vocabGroups.file", Button::Ghost, |d| {
                        d.effects.push(Effect::Pick(Picker::Vocabulary))
                    }),
                    u.button("common.cancel", Button::Secondary, Desktop::cancel_dialog),
                    u.button("vocabGroups.confirmImport", Button::Primary, |d| {
                        d.save_words(true)
                    })
                    .active_if(!d.words.text.trim().is_empty()),
                ]),
            ]
        })
    }
    fn group_dialog(&mut self, preset: Option<VocabularyPreset>) {
        let Some(lib) = &self.library else { return };
        self.words.revision = Some(lib.revision);
        self.words.preset_name = preset.as_ref().map(|p| p.name.clone()).unwrap_or_default();
        self.words.text = lib
            .vocabulary
            .iter()
            .filter(|e| preset.as_ref().is_some_and(|p| p.entries.contains(&e.id)))
            .map(|e| e.term.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        self.words.preset = preset;
        self.dialog("vocabGroups.name", |d, u| {
            vec![
                u.field("vocabGroups.name", &d.words.preset_name, |d, v| {
                    d.words.preset_name = v
                }),
                u.editor(
                    "preset-words",
                    "vocabGroups.lines",
                    &d.words.text,
                    Field::Multi(6),
                    |d, v| d.words.text = v,
                ),
                u.footer(vec![
                    u.button("common.cancel", Button::Secondary, Desktop::cancel_dialog),
                    u.button("vocab.editSave", Button::Primary, |d| d.save_group())
                        .active_if(!d.words.preset_name.trim().is_empty()),
                ]),
            ]
        })
    }
    fn new_word(&mut self, term: String) -> VocabularyEntry {
        let id =
            VocabularyId(self.library_id(|lib, id| lib.vocabulary.iter().any(|w| w.id.0 == id)));
        VocabularyEntry {
            id,
            term,
            note: None,
            hits: 0,
            pronunciation: None,
            language: None,
            enabled: true,
            learned: false,
        }
    }
    fn save_group(&mut self) {
        let Some(revision) = self.words.revision else {
            return;
        };
        let mut group = self
            .words
            .preset
            .take()
            .unwrap_or_else(|| VocabularyPreset {
                id: VocabularyPresetId(
                    self.library_id(|lib, id| lib.vocabulary_presets.iter().any(|p| p.id.0 == id)),
                ),
                name: String::new(),
                entries: vec![],
                enabled: true,
            });
        group.name = self.words.preset_name.clone();
        let terms = self.words.text.lines().map(str::to_owned).collect();
        self.command(Command::Knowledge(KnowledgeCommand::SavePresetTerms {
            expected_revision: revision,
            preset: group,
            terms,
        }));
        self.modal = None;
    }
    fn save_words(&mut self, importing: bool) {
        let Some(expected_revision) = self.words.revision else {
            return;
        };
        if importing {
            self.command(Command::Knowledge(KnowledgeCommand::ImportVocabulary {
                expected_revision,
                preset: self.words.group,
                terms: self.words.text.lines().map(str::to_owned).collect(),
            }));
        } else {
            let mut changes = vec![];
            let editing = self.words.draft.is_some();
            let mut word = self
                .words
                .draft
                .take()
                .unwrap_or_else(|| self.new_word(self.words.text.clone()));
            word.term = self.words.text.clone();
            word.pronunciation =
                (!self.words.pronunciation.is_empty()).then(|| self.words.pronunciation.clone());
            let id = word.id;
            changes.push(KnowledgeChange::SaveVocabulary(word));
            if !editing
                && let Some(mut group) = self
                    .library
                    .iter()
                    .flat_map(|lib| &lib.vocabulary_presets)
                    .find(|p| Some(p.id) == self.words.group)
                    .cloned()
            {
                group.entries.push(id);
                changes.push(KnowledgeChange::SaveVocabularyPreset(group));
            }
            self.library_change(expected_revision, changes);
        }
        self.modal = None;
    }
    pub(super) fn corrections(&self, u: &Ui) -> Control {
        let Some(lib) = &self.library else {
            return u.loading();
        };
        let w = &self.words;
        let revision = lib.revision;
        let mut form = vec![
            u.field(
                "vocab.corrections.patternPlaceholder",
                &w.pattern,
                |d, v| d.words.pattern = v,
            )
            .style(|l| l.hide_label = true)
            .grow(),
            u.glyph("arrowRight", 16., u.p.muted),
            u.field(
                "vocab.corrections.replacementPlaceholder",
                &w.replacement,
                |d, v| d.words.replacement = v,
            )
            .style(|l| l.hide_label = true)
            .grow(),
            u.tap(
                "regex-toggle",
                u.t("vocab.corrections.regexToggle"),
                Kind::Checkbox(w.regex),
                |d| d.words.regex = !d.words.regex,
            ),
            u.button(
                if w.rule.is_none() {
                    "common.add"
                } else {
                    "vocab.editSave"
                },
                Button::Primary,
                move |d| {
                    let existing = d.words.rule.take();
                    let expected = if existing.is_some() {
                        d.words.revision.unwrap_or(revision)
                    } else {
                        revision
                    };
                    let id = existing.as_ref().map(|v| v.id).unwrap_or_else(|| {
                        CorrectionId(
                            d.library_id(|lib, id| lib.corrections.iter().any(|v| v.id.0 == id)),
                        )
                    });
                    let rule = CorrectionRule {
                        id,
                        original: std::mem::take(&mut d.words.pattern),
                        replacement: std::mem::take(&mut d.words.replacement),
                        learned: existing.as_ref().is_some_and(|v| v.learned),
                        is_regex: std::mem::take(&mut d.words.regex),
                        enabled: existing.as_ref().is_none_or(|v| v.enabled),
                        language: existing.and_then(|v| v.language),
                    };
                    d.library_change(expected, vec![KnowledgeChange::SaveCorrection(rule)]);
                },
            )
            .active_if(!w.pattern.is_empty()),
        ];
        if w.rule.is_some() {
            form.push(u.button("common.cancel", Button::Ghost, |d| {
                d.words.rule = None;
                d.words.pattern.clear();
                d.words.replacement.clear();
                d.words.regex = false;
            }))
        }
        let narrow = u.env.width < 940.;
        let actions = form.split_off(3);
        let fields = u.row(form).gap(10.);
        let controls = u.row(actions).gap(12.).wrap();
        let mut body = vec![
            u.header("vocab.corrections.title", "vocab.corrections.tip", vec![]),
            if narrow {
                u.col(vec![fields, controls])
            } else {
                u.row(vec![fields.grow(), controls]).gap(12.)
            },
        ];
        if w.regex {
            body.push(u.hint("vocab.corrections.regexHint"))
        }
        let learned = lib
            .corrections
            .iter()
            .filter(|v| v.learned)
            .map(|v| KnowledgeChange::DeleteCorrection(v.id))
            .collect::<Vec<_>>();
        if !learned.is_empty() {
            body.push(u.row(vec![
                u.tap(
                    "learned",
                    u.count("vocab.corrections.onlyLearned", learned.len()),
                    Kind::Toggle(w.learned_only),
                    |d| d.words.learned_only = !d.words.learned_only,
                ),
                u.button(
                    "vocab.corrections.removeAllLearned",
                    Button::Destructive,
                    move |d| {
                        let changes = learned.clone();
                        d.confirm_with(
                            "vocab.corrections.removeAllLearned",
                            "vocab.corrections.deleteLearnedTarget",
                            vec![("count", changes.len().to_string())],
                            move |d| d.library_change(revision, changes.clone()),
                        )
                    },
                ),
            ]))
        }
        let mut rows = self.suggestions(u, None, true);
        for rule in lib
            .corrections
            .iter()
            .filter(|r| !w.learned_only || r.learned)
        {
            let id = rule.id;
            let target = rule.original.clone();
            let edit = rule.clone();
            let mut changed = rule.clone();
            changed.enabled = !rule.enabled;
            let cell = |value: &str| {
                u.text(value, 14., Weight::Regular, u.p.ink)
                    .lines(1)
                    .grow()
                    .tooltip(value)
            };
            let mut row = vec![
                cell(&rule.original),
                u.glyph("arrowRight", 15., u.p.muted),
                cell(&rule.replacement),
            ];
            if rule.is_regex && (!narrow || u.env.width >= 790.) {
                row.push(
                    u.text(
                        u.t("vocab.corrections.regexToggle"),
                        12.,
                        Weight::Medium,
                        u.p.blue,
                    )
                    .fill(u.p.subtle)
                    .round(7.)
                    .pad(3., 7.),
                );
            }
            if rule.learned && !narrow {
                row.push(
                    u.text(
                        u.t("vocab.corrections.learnedBadge"),
                        12.,
                        Weight::Medium,
                        u.p.secondary,
                    )
                    .fill(u.p.subtle)
                    .round(7.)
                    .pad(3., 7.),
                );
            }
            row.push(
                u.tap(
                    ("rule", id.0),
                    &rule.original,
                    Kind::Toggle(rule.enabled),
                    move |d| {
                        d.library_change(
                            revision,
                            vec![KnowledgeChange::SaveCorrection(changed.clone())],
                        )
                    },
                )
                .style(|l| l.hide_label = true),
            );
            row.push(
                u.icon(("edit-rule", id.0), "vocab.edit", "pencil", move |d| {
                    d.words.revision = Some(revision);
                    d.words.pattern = edit.original.clone();
                    d.words.replacement = edit.replacement.clone();
                    d.words.regex = edit.is_regex;
                    d.words.rule = Some(edit.clone());
                }),
            );
            row.push(u.icon(
                ("remove-rule", id.0),
                "vocab.corrections.removeAria",
                "trash",
                move |d| {
                    d.confirm_with(
                        "common.delete",
                        "vocab.corrections.deleteScope",
                        vec![("target", target.clone())],
                        move |d| {
                            d.library_change(revision, vec![KnowledgeChange::DeleteCorrection(id)])
                        },
                    )
                },
            ));
            if !rows.is_empty() {
                rows.push(u.divider());
            }
            rows.push(u.row(row).height(53.).gap(14.).pad(0., 14.));
        }
        if rows.is_empty() {
            rows.push(u.hint("emptyStates.firstUse.correctionsTitle"))
        }
        body.push(
            u.col(rows)
                .gap(0.)
                .scroll("rules")
                .fill(u.p.card)
                .round(16.)
                .style(|l| l.clip = true),
        );
        u.col(body)
    }
}
