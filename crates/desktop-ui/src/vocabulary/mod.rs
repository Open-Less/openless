mod import;
mod removal;
use removal::{Removal, collapsing_rows};
mod rules;
mod selection_bar;
use crate::{
    actions::{Field, MenuEntry},
    shell::Workspace,
    ui::{ListDeleteCollapse, OverlayScroll, Popconfirm, control_height, space, type_size},
    widgets::*,
};
use gpui::{prelude::*, *};
use openless_core::{
    DictionaryEntry, VocabPreset,
    vocabulary::{
        editor::{GroupDraft, VocabularySnapshot as Store, WordFilter, edited_phrase},
        import::ImportPreview,
    },
};
use std::collections::HashSet;

#[derive(Debug, PartialEq)]
struct FilterLayout {
    below: bool,
    wrap: bool,
}

fn filter_layout(avail: f32, group_width: f32, text_width: f32, stacked: bool) -> FilterLayout {
    // Three padded labels, two icons with gaps, two track insets and two separators.
    let filters = text_width + 6. * space::CONTROL + 2. * (13. + 4.) + 4. * space::INSET;
    let group = group_width + space::INSET + control_height::DEFAULT;
    FilterLayout {
        below: stacked || avail < 180. + filters + group + 3. * 10.,
        wrap: filters > avail,
    }
}

fn preset_label(preset: &VocabPreset, lang: crate::locale::Language) -> SharedString {
    static SHIPPED: std::sync::LazyLock<Vec<(String, String)>> = std::sync::LazyLock::new(|| {
        openless_core::vocabulary::builtin_vocab_presets()
            .into_iter()
            .map(|p| (p.id, p.name))
            .collect()
    });
    if SHIPPED
        .iter()
        .any(|(id, name)| id == &preset.id && name == &preset.name)
        && let Some(label) = lang.find(&format!("desktop.preset.{}", preset.id))
    {
        return label;
    }
    preset.name.clone().into()
}

#[derive(Default)]
pub struct Vocabulary {
    removal: Option<Removal>,
    staged: Option<Store>,
    rule_scroll: UniformListScrollHandle,
    data: Store,
    loading: bool,
    error: Option<SharedString>,
    rule_error: Option<SharedString>,
    rule_is_regex: bool,
    editing_rule_id: Option<String>,
    dirty: bool,
    loaded: bool,
    selecting: bool,
    selected: HashSet<String>,
    anchor: Option<String>,
    learned_only: bool,
    filter: WordFilter,
    visible: Vec<usize>,
    previous: Option<(String, WordFilter)>,
    columns: usize,
    scroll: UniformListScrollHandle,
    selected_templates: HashSet<usize>,
    pub(crate) batch: import::Import,
}

impl Workspace {
    pub fn refresh_vocabulary(&mut self, cx: &mut Context<Self>) {
        if self.vocabulary.loading {
            self.vocabulary.dirty = true;
            return;
        }
        self.vocabulary.loading = true;
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(tokio::task::spawn_blocking(move || core.vocabulary_snapshot()).await??) },
            |s, result, cx| {
                let v = &mut s.vocabulary;
                v.loading = false;
                match result {
                    Ok(data) => s.receive_vocabulary(data, cx),
                    Err(error) => {
                        if let Some(target) = v.removal.clone() {
                            v.finish_removal(&target);
                        }
                        let raw = error.to_string();
                        v.error = Some(raw.clone().into());
                        let is_corrections = s.page == crate::shell::Page::Corrections;
                        let has_existing = if is_corrections {
                            !v.data.rules.is_empty()
                        } else {
                            !v.data.words.is_empty()
                        };
                        if has_existing {
                            let scope = if is_corrections {
                                ErrorScope::Corrections
                            } else {
                                ErrorScope::Vocab
                            };
                            let msg = crate::error_map::map_toast(&s.lang, scope, &raw);
                            s.toast(msg, true, cx);
                        }
                    }
                }
                if std::mem::take(&mut s.vocabulary.dirty) {
                    s.refresh_vocabulary(cx);
                }
            },
        );
    }
    fn choose_group(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        if self.vocabulary.data.active == id || self.vocabulary.loading {
            return;
        }
        let core = self.desktop.core.clone();
        self.work(
            cx,
            async move { Ok(core.set_active_vocabulary_group(id.as_deref())?) },
            |s, result, cx| {
                if let Err(e) = result {
                    s.toast(e.to_string(), true, cx);
                }
            },
        );
    }
    fn group_editor(&mut self, new: bool, w: &mut Window, cx: &mut Context<Self>) {
        let expected = if new {
            None
        } else {
            self.vocabulary.data.current().cloned()
        };
        let name = expected
            .as_ref()
            .map(|g| g.name.clone())
            .unwrap_or_default();
        let lines = expected
            .as_ref()
            .map(|g| g.phrases.join("\n"))
            .unwrap_or_default();
        let group = GroupDraft::new(expected);
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t(if new {
                    "vocabGroups.create"
                } else {
                    "vocabGroups.edit"
                }),
                "",
                self.t("vocab.editSave"),
            )
            .fields(vec![
                Field::new(self.t("vocabGroups.name"), name),
                Field::new(self.t("vocabGroups.lines"), lines).lines(8),
            ]),
            w,
            cx,
            move |s, values, _, cx| {
                let core = s.desktop.core.clone();
                let group = group.clone();
                s.save_dialog(
                    cx,
                    async move { Ok(core.save_vocabulary_group(group, values[0].clone(), &values[1])?) },
                    |s, _, cx| s.toast(s.t("common.saved"), false, cx),
                );
            },
        );
    }
    fn delete_group(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.vocabulary.data.current().cloned() else {
            return;
        };
        self.destructive(
            self.t("vocabGroups.delete"),
            self.lang
                .fmt("vocabGroups.deleteConfirm", &[("name", group.name.clone())]),
            self.t("common.delete"),
            w,
            cx,
            move |s, _, cx| {
                let core = s.desktop.core.clone();
                let expected = group.clone();
                s.save_dialog(
                    cx,
                    async move { Ok(core.remove_vocabulary_group(expected)?) },
                    |s, _, cx| s.toast(s.t("common.deleted"), false, cx),
                );
            },
        );
    }
    pub(crate) fn add_word(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.vocabulary.selected_templates.clear();
        let target = self.vocabulary.data.active.clone();
        let name = self
            .vocabulary
            .data
            .current()
            .map_or_else(|| self.t("vocabGroups.default"), |g| g.name.clone().into());
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t("vocab.newWordTitle"),
                self.lang
                    .fmt("vocabGroups.importTarget", &[("name", name.to_string())]),
                self.t("common.add"),
            )
            .fields(vec![
                Field::new(self.t("vocab.newWord"), "")
                    .placeholder(self.t("vocab.newWordInputPlaceholder")),
            ]),
            w,
            cx,
            move |s, values, _, cx| {
                let preview = s
                    .vocabulary
                    .data
                    .manual_import(&values[0], &s.vocabulary.selected_templates);
                s.append_words(target.clone(), preview, cx);
            },
        );
        self.dialog_submit_when(|s, cx| {
            !s.dialog_field_value(0, cx).trim().is_empty()
                || !s.vocabulary.selected_templates.is_empty()
        });
        self.dialog_content(|s, cx| {
            let p = s.p;
            if s.vocabulary.data.official.is_empty() {
                return col();
            }
            col()
                .gap(dp(8.))
                .child(label(s.t("vocab.newWordTemplates"), 13., p.secondary))
                .child(
                    OverlayScroll::new(
                        "templates",
                        p,
                        col().gap(dp(4.)).children(
                            s.vocabulary
                                .data
                                .official
                                .iter()
                                .enumerate()
                                .map(|(i, item)| {
                                    let selected = s.vocabulary.selected_templates.contains(&i);
                                    let name = preset_label(item, s.lang);
                                    row()
                                        .id(("template", i))
                                        .checkbox(name.clone(), selected)
                                        .gap(dp(8.))
                                        .h(dp(36.))
                                        .flex_shrink_0()
                                        .px(dp(12.))
                                        .rounded(radius::inner(radius::DIALOG, 20.))
                                        .cursor_pointer()
                                        .hover(move |d| d.bg(p.surface))
                                        .child(p.check(selected))
                                        .child(
                                            p.truncated(name, 13., FontWeight::NORMAL, p.text)
                                                .flex_1(),
                                        )
                                        .child(p.numeric(
                                            s.lang.count(
                                                "vocab.newWordTemplateCount",
                                                item.phrases.len(),
                                            ),
                                            12.,
                                            p.muted,
                                        ))
                                        .on_press(s.click(cx, move |s, _, cx| {
                                            if !s.vocabulary.selected_templates.remove(&i) {
                                                s.vocabulary.selected_templates.insert(i);
                                            }
                                            cx.notify();
                                        }))
                                }),
                        ),
                    )
                    .fit_content()
                    .surface(p.card)
                    .max_h(dp(246.)),
                )
        });
    }
    fn append_words(
        &mut self,
        target: Option<String>,
        preview: ImportPreview,
        cx: &mut Context<Self>,
    ) {
        if preview.words.is_empty() {
            self.problem(self.t("vocab.editEmpty"), cx);
            return;
        }
        let core = self.desktop.core.clone();
        self.save_dialog(
            cx,
            async move { Ok(core.import_vocabulary(target.as_deref(), preview)?) },
            move |s, summary, cx| {
                s.vocabulary.batch = Default::default();
                s.toast(
                    s.lang.fmt(
                        "vocabGroups.importSummary",
                        &[
                            ("added", summary.added.to_string()),
                            ("skipped", summary.skipped.to_string()),
                        ],
                    ),
                    false,
                    cx,
                );
            },
        );
    }
    fn edit_word(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.vocabulary.data.edit_target(index) else {
            return;
        };
        let entry = &self.vocabulary.data.words[index];
        self.dialog(
            crate::actions::DialogSpec::new(
                self.t("vocab.editTitle"),
                "",
                self.t("vocab.editSave"),
            )
            .fields(vec![Field::new(
                self.t("vocab.newWord"),
                entry.phrase.clone(),
            )]),
            w,
            cx,
            move |s, values, _, cx| {
                let Some(phrase) = edited_phrase(&values[0]) else {
                    s.problem(s.t("vocab.editEmpty"), cx);
                    return;
                };
                let core = s.desktop.core.clone();
                let target = target.clone();
                s.save_dialog(
                    cx,
                    async move { Ok(core.edit_word(target, phrase)?) },
                    |s, _, cx| s.toast(s.t("common.saved"), false, cx),
                );
            },
        );
    }
    pub(crate) fn load_vocabulary_sync_for_selftest(
        &mut self,
        cx: &mut Context<Self>,
    ) -> UniformListScrollHandle {
        let data = self
            .desktop
            .core
            .vocabulary_snapshot()
            .expect("read seeded vocabulary");
        self.receive_vocabulary(data, cx);
        self.vocabulary.scroll.clone()
    }

    fn word_action(&mut self, index: usize, extend: bool, w: &mut Window, cx: &mut Context<Self>) {
        let v = &mut self.vocabulary;
        let Some(word) = v.data.words.get(index) else {
            return;
        };
        if v.selecting {
            let id = word.id.clone();
            if extend
                && let Some(anchor) = v.anchor.as_ref()
                && let Some(first) = v
                    .visible
                    .iter()
                    .position(|&i| v.data.words[i].id == *anchor)
                && let Some(end) = v.visible.iter().position(|&i| i == index)
            {
                v.selected.extend(
                    v.visible[first.min(end)..=first.max(end)]
                        .iter()
                        .map(|&i| v.data.words[i].id.clone()),
                );
            } else {
                if !v.selected.remove(&id) {
                    v.selected.insert(id.clone());
                }
                v.anchor = Some(id);
            }
            cx.notify();
        } else {
            self.edit_word(index, w, cx);
        }
    }

    fn word_card(&self, index: usize, cx: &Context<Self>) -> ListDeleteCollapse {
        let v = &self.vocabulary;
        let word = &v.data.words[index];
        let id = word.id.clone();
        let p = self.p;
        let selected = v.selected.contains(&id);
        let group = SharedString::from(format!("vocab-card-{index}"));
        let cell_width = (self.size.width
            - crate::shell::SIDEBAR_WIDTH_DP
            - 48.
            - 10. * v.columns.saturating_sub(1) as f32)
            / v.columns.max(1) as f32;
        let mut card = row()
            .id(("term", index))
            .group(group.clone())
            .w_full()
            .gap(dp(8.))
            .rounded(radius::md())
            .h(dp(44.))
            .px(dp(12.))
            .cursor_pointer()
            .bg(if selected { p.subtle } else { p.card })
            .hover(move |d| d.bg(if selected { p.subtle } else { p.surface }))
            // Nested actions prevent on_press from inferring the card label.
            .when_else(
                v.selecting,
                |d| {
                    d.checkbox(word.phrase.clone(), selected)
                        .child(p.check(selected))
                },
                |d| d.named(word.phrase.clone()),
            )
            .when(!v.selecting && cell_width >= 232., |d| {
                d.child(icon(
                    if word.is_learned() {
                        "sparkle"
                    } else {
                        "feather"
                    },
                    13.,
                    p.muted,
                ))
            })
            .child(
                p.truncated(
                    word.phrase.clone(),
                    13.5,
                    FontWeight::MEDIUM,
                    if word.enabled { p.ink } else { p.muted },
                )
                .flex_1(),
            );
        if !v.selecting {
            if word.hits > 0 && cell_width >= 248. {
                card = card.child(
                    p.numeric(self.lang.number(word.hits), 11., p.muted)
                        .flex_shrink_0(),
                );
            }
            let tool = |key: &'static str, glyph: &str, hint: SharedString| {
                p.tool_in((key, index), glyph, hint, "vocab-grid", Placement::Top)
                    .size(dp(26.))
                    .opacity(0.28)
                    .focusable()
                    .focus(|s| s.opacity(1.))
                    .group_hover(group.clone(), |s| s.opacity(1.0))
            };
            card = card
                .child(
                    tool("edit-term", "pencil", self.t("vocab.edit"))
                        .on_press(self.click(cx, move |s, w, cx| s.edit_word(index, w, cx))),
                )
                .child(self.word_delete_trigger(
                    word,
                    tool("delete-term", "trash", self.t("vocab.removeAria")),
                    cx,
                ));
        }
        let card = card.on_press(cx.listener(move |s, e: &ClickEvent, w, cx| {
            s.word_action(index, e.modifiers().shift, w, cx)
        }));
        self.vocabulary_removal(
            Removal::Word(id),
            div()
                .h(dp(52.))
                .py(dp(4.))
                .when(
                    v.columns == 1
                        && v.staged.is_some()
                        && matches!(v.removal, Some(Removal::Word(_))),
                    |d| d.pr(dp(space::SECTION)),
                )
                .child(card),
            cx,
        )
    }

    pub(crate) fn vocab_escape(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let search_key = crate::actions::search_key_for_page(crate::shell::Page::Vocab);
        if self.input_focused(search_key, w, cx) || !self.input_value(search_key, cx).is_empty() {
            self.reset_input(search_key);
            w.focus(&self.focus);
        } else if self.vocabulary.selecting {
            self.vocabulary.exit_selection();
        } else {
            return false;
        }
        cx.notify();
        true
    }
    pub fn vocabulary_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let search_key = crate::actions::search_key_for_page(crate::shell::Page::Vocab);
        let search = self.input_search(search_key, self.t("vocab.searchPlaceholder"), w, cx);
        let query = self.input_value(search_key, cx).trim().to_owned();
        let v = &mut self.vocabulary;
        let avail = (self.size.width - crate::shell::SIDEBAR_WIDTH_DP - 48.).max(200.);
        let columns = ((avail + 10.) / 206.).floor().clamp(1., 5.) as usize;
        if v.previous
            .as_ref()
            .is_none_or(|(q, f)| *q != query || *f != v.filter)
            || v.columns != columns
        {
            v.columns = columns;
            v.visible = v.data.matching_words(&query, v.filter);
            if v.previous.is_some() {
                v.scroll.scroll_to_item(0, ScrollStrategy::Top);
            }
            v.previous = Some((query.clone(), v.filter));
        }
        let v = &self.vocabulary;
        let mut choices = vec![
            MenuEntry::new(
                0,
                "check",
                self.t(if v.selecting {
                    "vocab.doneSelecting"
                } else {
                    "vocab.selecting"
                }),
            ),
            MenuEntry::new(1, "textSelect", self.t("vocab.selectAllVisible"))
                .disabled(v.visible.is_empty()),
            MenuEntry::new(2, "upload", self.t("vocabGroups.import")).divider(true),
        ];
        if v.data.active.is_some() {
            choices.push(MenuEntry::new(3, "pencil", self.t("vocabGroups.edit")).divider(true));
            choices.push(MenuEntry::new(4, "trash", self.t("vocabGroups.delete")).danger(true));
        }
        let tools = self.action_menu(
            "vocab-more",
            self.t("vocab.title"),
            choices,
            cx,
            |s, choice, w, cx| {
                match choice {
                    0 => s.vocabulary.toggle_selection(),
                    1 => s.select_visible(),
                    2 => s.import_words(w, cx),
                    3 => s.group_editor(false, w, cx),
                    _ => s.delete_group(w, cx),
                }
                cx.notify();
            },
        );
        let default_group = self.t("vocabGroups.default");
        let label = v
            .data
            .current()
            .map_or_else(|| default_group.clone(), |g| g.name.clone().into());
        let mut groups = vec![(default_group, v.data.active.is_none())];
        let mut keys = vec![None];
        for group in v.data.groups.iter().rev() {
            groups.push((
                group.name.clone().into(),
                v.data.active.as_ref() == Some(&group.id),
            ));
            keys.push(Some(group.id.clone()));
        }
        let group_picker = self.picker_select(
            "groups".into(),
            self.t("vocabGroups.active"),
            label,
            true,
            Some(p.surface),
            groups,
            cx,
            move |s, index, _, cx| {
                if let Some(id) = keys.get(index) {
                    s.choose_group(id.clone(), cx);
                }
            },
        );
        let group_width = if self.size.width < 940. { 152. } else { 180. };
        let group_strip = row()
            .gap(dp(space::INSET))
            .flex_shrink_0()
            .child(div().w(dp(group_width)).child(group_picker))
            .child(
                p.tool("new-group", "plus", self.t("vocabGroups.create"))
                    .size(dp(control_height::DEFAULT))
                    .bg(p.secondary_fill())
                    .border_1()
                    .border_color(p.secondary_border())
                    .on_press(self.click(cx, |s, w, cx| s.group_editor(true, w, cx))),
            );
        let segments = p.segments();
        let keys = [
            (WordFilter::All, "vocab.filter.all"),
            (WordFilter::Learned, "vocab.filter.auto"),
            (WordFilter::Manual, "vocab.filter.manual"),
        ];
        let text_width = keys
            .iter()
            .map(|(_, key)| {
                p.text_width(w, self.t(key), type_size::SMALL, FontWeight::MEDIUM)
                    .ceil()
            })
            .sum::<f32>();
        let layout = filter_layout(
            avail,
            group_width,
            text_width,
            self.prefs.stacked_row_layout,
        );
        // A wrapping track needs a definite width or flex can measure just its first line.
        let filters = segments
            .track()
            .when(layout.wrap, |d| d.w_full().flex_wrap())
            .children(keys.into_iter().map(|(filter, key)| {
                let active = v.filter == filter;
                segments
                    .option(key, self.t(key), active)
                    .when(filter != WordFilter::All, |d| {
                        d.child(icon(
                            if filter == WordFilter::Learned {
                                "sparkle"
                            } else {
                                "feather"
                            },
                            13.,
                            if active { p.text } else { p.muted },
                        ))
                    })
                    .child(self.t(key))
                    .on_press(self.click(cx, move |s, _, cx| {
                        s.vocabulary.filter = filter;
                        cx.notify();
                    }))
            }));
        let (inline, below) = if layout.below {
            (None, Some(filters))
        } else {
            (Some(filters), None)
        };
        let count_text = if query.is_empty() && v.filter == WordFilter::All {
            self.lang
                .count("vocab.newWordTemplateCount", v.data.words.len())
                .to_string()
        } else {
            format!(
                "{} / {}",
                self.lang.number(v.visible.len()),
                self.lang.number(v.data.words.len())
            )
        };
        let add = p
            .primary("add-word", self.t("vocab.newWord"))
            .h(dp(34.))
            .px(dp(12.))
            .gap(dp(4.))
            .child(icon("plus", 14., p.bg))
            .on_press(self.click(cx, |s, w, cx| s.add_word(w, cx)));
        let toolbar = col()
            .flex_shrink_0()
            .gap(dp(10.))
            .child(
                row()
                    .gap(dp(10.))
                    .justify_between()
                    .child(div().w(dp(230.)).min_w_0().child(search))
                    .children(inline)
                    .when(!layout.below, |d| d.child(div().flex_grow()))
                    .child(group_strip),
            )
            .when_some(below, |d, filters| {
                d.child(row().w_full().flex_none().child(filters))
            });
        let learned_bar =
            selection_bar::learned_bar_visible(v.filter, v.visible.len()).then(|| {
                div().pt(dp(12.)).child(
                    row()
                        .justify_between()
                        .flex_wrap()
                        .gap(dp(8.))
                        .px(dp(12.))
                        .py(dp(8.))
                        .rounded(radius::md())
                        .bg(p.surface)
                        .child(p.numeric(
                            self.lang.count("vocab.learnedSection", v.visible.len()),
                            13.,
                            p.secondary,
                        ))
                        .child(
                            p.button("remove-learned", self.t("vocab.removeAllLearned"))
                                .text_color(p.red)
                                .when_else(
                                    v.selecting,
                                    |d| d.opacity(0.42).cursor_default(),
                                    |d| {
                                        d.on_press(self.click(cx, |s, w, cx| {
                                            s.remove_words(
                                                s.vocabulary
                                                    .visible
                                                    .iter()
                                                    .map(|&i| s.vocabulary.data.words[i].id.clone())
                                                    .collect(),
                                                w,
                                                cx,
                                            );
                                        }))
                                    },
                                ),
                        ),
                )
            });
        let selection_bar = crate::motion::Disclosure {
            id: "vocab-selection-bar".into(),
            body: self.vocab_selection_bar(w, cx),
        };
        let page = col()
            .flex_1()
            .min_h_0()
            .gap(dp(12.))
            .child(
                row()
                    .items_start()
                    .pr(dp(space::SECTION))
                    .gap(dp(10.))
                    .child(p.heading("", self.t("vocab.title"), self.t("vocab.desc")))
                    .child(
                        row()
                            .gap(dp(8.))
                            .flex_shrink_0()
                            .when(self.size.width >= 780., |d| {
                                d.child(
                                    p.numeric_badge(count_text, 66.)
                                        .bg(p.surface)
                                        .text_color(p.secondary),
                                )
                            })
                            .child(add)
                            .child(tools),
                    ),
            )
            .child(
                col()
                    .flex_shrink_0()
                    .pr(dp(space::SECTION))
                    .child(toolbar)
                    .child(crate::motion::Disclosure {
                        id: "vocab-learned-bar".into(),
                        body: learned_bar,
                    }),
            );
        let body: AnyElement = if v.visible.is_empty() {
            if v.loading && !v.loaded && v.error.is_none() {
                let skel_rows =
                    crate::skeleton::fill_rows((self.size.height - 200.).max(300.), 52., 6, 24);
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .pr(dp(space::SECTION))
                    .pt(dp(4.))
                    .child(crate::skeleton::card_grid_gapped(
                        "vocab-skel",
                        p,
                        columns,
                        columns * skel_rows,
                        44.,
                        10.,
                        8.,
                    ))
                    .into_any_element()
            } else {
                let state = if let Some(raw) = &v.error {
                    self.empty_failed(
                        "vocab-failed",
                        EmptySize::Page,
                        ErrorScope::Vocab,
                        raw,
                        v.loading,
                        self.click(cx, |s, _, cx| s.refresh_vocabulary(cx)),
                    )
                } else if v.data.words.is_empty() && query.is_empty() && v.filter == WordFilter::All
                {
                    let mut state = self
                        .empty_state(
                            "vocab-first-use",
                            EmptySize::Page,
                            EmptyKind::FirstUse,
                            self.t("emptyStates.firstUse.vocabTitle"),
                        )
                        .description(self.t("emptyStates.firstUse.vocabDesc"))
                        .wireframe(Wireframe::VocabGrid)
                        .primary(EmptyAction::new(
                            "add-first",
                            self.t("emptyStates.firstUse.vocabAdd"),
                            self.click(cx, |s, w, cx| s.add_word(w, cx)),
                        ));
                    if !v.data.official.is_empty() {
                        state = state.secondary(EmptyAction::new(
                            "import-preset-first",
                            self.t("emptyStates.firstUse.vocabPreset"),
                            self.click(cx, |s, w, cx| s.import_words(w, cx)),
                        ));
                    }
                    state
                } else {
                    let title = if !query.is_empty() {
                        self.lang.fmt(
                            "emptyStates.noResults.vocabSearchTitle",
                            &[("query", query.clone())],
                        )
                    } else {
                        self.t("emptyStates.noResults.vocabFilterTitle")
                    };
                    let primary_label = self.t(if !query.is_empty() {
                        "emptyStates.clearSearch"
                    } else {
                        "emptyStates.clearFilters"
                    });
                    let has_both = !query.is_empty() && v.filter != WordFilter::All;
                    let mut state = self
                        .empty_state(
                            "vocab-no-results",
                            EmptySize::Page,
                            EmptyKind::NoResults,
                            title,
                        )
                        .description(self.t("emptyStates.noResults.vocabDesc"))
                        .wireframe(Wireframe::NoResults)
                        .primary(EmptyAction::new(
                            "clear-vocab-filter",
                            primary_label,
                            self.click(cx, move |s, _, cx| {
                                let key =
                                    crate::actions::search_key_for_page(crate::shell::Page::Vocab);
                                if has_both {
                                    s.reset_input(key);
                                } else {
                                    s.vocabulary.filter = WordFilter::All;
                                    s.reset_input(key);
                                }
                                cx.notify();
                            }),
                        ));
                    if has_both {
                        state = state.secondary(EmptyAction::new(
                            "show-all-vocab",
                            self.t("emptyStates.showAll"),
                            self.click(cx, |s, _, cx| {
                                s.vocabulary.filter = WordFilter::All;
                                s.reset_input(crate::actions::search_key_for_page(
                                    crate::shell::Page::Vocab,
                                ));
                                cx.notify();
                            }),
                        ));
                    }
                    state
                };
                OverlayScroll::new(
                    "vocab-empty-scroll",
                    p,
                    col().pr(dp(space::SECTION)).child(state),
                )
                .flex_1()
                .into_any_element()
            }
        } else if columns == 1 && v.staged.is_some() && matches!(v.removal, Some(Removal::Word(_)))
        {
            collapsing_rows(
                "words-exit",
                p,
                &v.scroll,
                v.visible.len(),
                dp(52.).to_pixels(w.rem_size()),
                |range| {
                    range
                        .map(|pos| self.word_card(v.visible[pos], cx))
                        .collect()
                },
            )
            .into_any_element()
        } else {
            let row_count = v.visible.len().div_ceil(columns);
            col()
                .hover_group("vocab-grid")
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(
                    OverlayScroll::uniform(
                        "vocabulary-grid",
                        p,
                        uniform_list(
                            "words",
                            row_count,
                            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                                range
                                    .map(|row_index| {
                                        row()
                                            .w_full()
                                            .h(dp(52.))
                                            .pr(dp(space::SECTION))
                                            .gap(dp(10.))
                                            .children((0..columns).map(|offset| {
                                                let card = s
                                                    .vocabulary
                                                    .visible
                                                    .get(row_index * columns + offset)
                                                    .map(|&i| s.word_card(i, cx));
                                                div().w_0().flex_1().min_w_0().children(card)
                                            }))
                                    })
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .with_item_height(dp(52.).to_pixels(w.rem_size())),
                        v.scroll.clone(),
                    )
                    .flex_1(),
                )
                .into_any_element()
        };
        col()
            .size_full()
            .child(page.child(body))
            .child(div().pr(dp(space::SECTION)).child(selection_bar))
    }
    fn select_visible(&mut self) {
        let v = &mut self.vocabulary;
        v.selecting = true;
        v.selected
            .extend(v.visible.iter().map(|&i| v.data.words[i].id.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::filter_layout;

    #[test]
    fn filters_move_as_a_group_before_wrapping_their_labels() {
        let wide = filter_layout(998., 180., 120., false);
        assert!(!wide.below && !wide.wrap);
        // The minimum window at 110% still fits all three Chinese labels in one row.
        let narrow = filter_layout(416., 152., 120., false);
        assert!(narrow.below && !narrow.wrap);
        let long_labels = filter_layout(416., 152., 310., false);
        assert!(long_labels.below && long_labels.wrap);
        let stacked = filter_layout(998., 180., 120., true);
        assert!(stacked.below && !stacked.wrap);
    }
}
