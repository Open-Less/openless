mod collect;
mod import;
mod rules;
use crate::{
    actions::{Field, MenuEntry},
    shell::Workspace,
    widgets::*,
};
use gpui::{prelude::*, *};
use openless_core::{
    CorrectionRule, DictionaryEntry, OpenLessBackend, VocabPreset, VocabPresetStore,
    shared_types::LEARNED_VOCAB_NOTE,
};
use std::collections::HashSet;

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
struct Store {
    groups: Vec<VocabPreset>,
    active: Option<String>,
    words: Vec<DictionaryEntry>,
    rules: Vec<CorrectionRule>,
    official: Vec<VocabPreset>,
    /// Raw preset store (custom groups + builtin overrides/disabled) so the
    /// 「输入法收集」 tab can import/remove whole libraries.
    preset_store: VocabPresetStore,
}
impl Store {
    fn current(&self) -> Option<&VocabPreset> {
        let id = self.active.as_ref()?;
        self.groups.iter().find(|g| g.id == *id)
    }
    fn read(core: &OpenLessBackend) -> anyhow::Result<Self> {
        let (active, groups) = core.vocabulary_groups()?;
        let words = if let Some(group) = groups.iter().find(|g| Some(&g.id) == active.as_ref()) {
            group
                .phrases
                .iter()
                .enumerate()
                .map(|(i, phrase)| DictionaryEntry {
                    id: format!("{}:{i}:{phrase}", group.id),
                    phrase: phrase.clone(),
                    enabled: true,
                    hits: 0,
                    note: None,
                    created_at: String::new(),
                })
                .collect()
        } else {
            core.list_vocabulary()?
        };
        let rules = core.list_correction_rules()?;
        let preset_store = core.list_vocabulary_presets()?;
        let mut catalog = preset_store.clone();
        catalog.custom.clear();
        let official = openless_core::vocabulary::resolve_vocab_presets(&catalog);
        Ok(Self {
            active,
            groups,
            words,
            rules,
            official,
            preset_store,
        })
    }
}
#[derive(Default)]
pub struct Vocabulary {
    data: Store,
    loading: bool,
    error: Option<SharedString>,
    rule_error: Option<SharedString>,
    dirty: bool,
    loaded: bool,
    selecting: bool,
    selected: HashSet<String>,
    anchor: Option<String>,
    learned_only: bool,
    filter: usize,
    /// Expanded cards on the 「输入法收集」 tab ("learned" / "lib:<id>").
    collect_open: HashSet<String>,
    visible: Vec<usize>,
    previous: Option<(String, usize)>,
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
            async move { tokio::task::spawn_blocking(move || Store::read(&core)).await? },
            |s, result, cx| {
                let v = &mut s.vocabulary;
                v.loading = false;
                match result {
                    Ok(data) => {
                        if v.data.active != data.active {
                            v.selected.clear();
                            v.anchor = None;
                            v.filter = 0;
                            v.selecting = false;
                            v.scroll.scroll_to_item(0, ScrollStrategy::Top);
                            s.ui.clear_search();
                        }
                        v.data = data;
                        v.error = None;
                        v.loaded = true;
                        v.previous = None;
                        let ids = v
                            .data
                            .words
                            .iter()
                            .map(|w| w.id.as_str())
                            .collect::<HashSet<_>>();
                        v.selected.retain(|key| ids.contains(key.as_str()));
                    }
                    Err(error) => {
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
        let group = expected.clone().unwrap_or_else(|| VocabPreset {
            id: format!("user-{}", uuid::Uuid::new_v4().simple()),
            name: String::new(),
            phrases: vec![],
        });
        self.dialog(
            self.t(if new {
                "vocabGroups.create"
            } else {
                "vocabGroups.edit"
            }),
            "",
            self.t("vocab.editSave"),
            vec![
                Field::new(self.t("vocabGroups.name"), group.name),
                Field::new(self.t("vocabGroups.lines"), group.phrases.join("\n")).lines(8),
            ],
            w,
            cx,
            move |s, values, _, cx| {
                let draft = VocabPreset {
                    id: group.id.clone(),
                    name: values[0].trim().into(),
                    phrases: values[1].lines().map(String::from).collect(),
                };
                let previous = expected.clone();
                let core = s.desktop.core.clone();
                s.save_dialog(
                    cx,
                    async move {
                        let saved = core.write_vocabulary_group(previous, draft)?;
                        if new {
                            core.set_active_vocabulary_group(Some(&saved.id))?;
                        }
                        Ok(())
                    },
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
            self.t("vocab.newWordTitle"),
            self.lang
                .fmt("vocabGroups.importTarget", &[("name", name.to_string())]),
            self.t("common.add"),
            vec![Field::new(self.t("vocab.newWordInputPlaceholder"), "")],
            w,
            cx,
            move |s, values, _, cx| {
                let mut words = vec![];
                if !values[0].trim().is_empty() {
                    words.push(values[0].trim().to_owned());
                }
                for (i, preset) in s.vocabulary.data.official.iter().enumerate() {
                    if s.vocabulary.selected_templates.contains(&i) {
                        words.extend_from_slice(&preset.phrases);
                    }
                }
                s.append_words(target.clone(), words, 0, cx);
            },
        );
        self.dialog_content(|s, cx| {
            let p = s.p;
            if s.vocabulary.data.official.is_empty() {
                return col();
            }
            col()
                .gap(dp(8.))
                .child(label(s.t("vocab.newWordTemplates"), 13., p.secondary))
                .child(
                    col()
                        .id("templates")
                        .max_h(dp(246.))
                        .overflow_y_scroll()
                        .gap(dp(4.))
                        .children(s.vocabulary.data.official.iter().enumerate().map(
                            |(i, item)| {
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
                                    .child(p.truncated(name, 13., FontWeight::NORMAL, p.text).flex_1())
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
                            },
                        )),
                )
        });
    }
    fn append_words(
        &mut self,
        target: Option<String>,
        words: Vec<String>,
        duplicates: usize,
        cx: &mut Context<Self>,
    ) {
        if words.is_empty() {
            self.problem(self.t("vocab.editEmpty"), cx);
            return;
        }
        let core = self.desktop.core.clone();
        let total = words.len() + duplicates;
        self.save_dialog(
            cx,
            async move { Ok(core.append_vocabulary_phrases(target.as_deref(), words)?) },
            move |s, added, cx| {
                s.vocabulary.batch = Default::default();
                s.toast(
                    s.lang.fmt(
                        "vocabGroups.importSummary",
                        &[
                            ("added", added.to_string()),
                            ("skipped", total.saturating_sub(added).to_string()),
                        ],
                    ),
                    false,
                    cx,
                );
            },
        );
    }
    fn edit_word(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.vocabulary.data.words.get(index).cloned() else {
            return;
        };
        let group = self.vocabulary.data.current().cloned();
        self.dialog(
            self.t("vocab.editTitle"),
            "",
            self.t("vocab.editSave"),
            vec![Field::new(self.t("vocab.newWord"), entry.phrase.clone())],
            w,
            cx,
            move |s, values, _, cx| {
                let phrase = values[0].trim().to_owned();
                if phrase.is_empty() {
                    s.problem(s.t("vocab.editEmpty"), cx);
                    return;
                }
                let core = s.desktop.core.clone();
                let expected = group.clone();
                let id = entry.id.clone();
                s.save_dialog(
                    cx,
                    async move {
                        if let Some(group) = expected {
                            let mut draft = group.clone();
                            draft.phrases[index] = phrase;
                            core.write_vocabulary_group(Some(group), draft)?;
                        } else {
                            core.update_vocabulary_phrase(&id, phrase)?;
                        }
                        Ok(())
                    },
                    |s, _, cx| s.toast(s.t("common.saved"), false, cx),
                );
            },
        );
    }
    fn remove_words(&mut self, ids: HashSet<String>, w: &mut Window, cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        let group = self.vocabulary.data.current().cloned();
        let words = &self.vocabulary.data.words;
        let selected: Vec<_> = words
            .iter()
            .enumerate()
            .filter(|(_, r)| ids.contains(&r.id))
            .collect();
        let title = if selected.len() == 1 {
            self.lang.fmt(
                "vocab.deleteWord",
                &[("phrase", selected[0].1.phrase.clone())],
            )
        } else {
            self.lang.count("vocab.deleteSelected", ids.len())
        };
        let indexes: HashSet<_> = selected.into_iter().map(|(i, _)| i).collect();
        self.destructive(
            title,
            self.t("vocab.deleteScope"),
            self.t("common.delete"),
            w,
            cx,
            move |s, _, cx| {
                let core = s.desktop.core.clone();
                let expected = group.clone();
                let ids = ids.clone();
                let indexes = indexes.clone();
                s.save_dialog(
                    cx,
                    async move {
                        if let Some(group) = expected {
                            let mut draft = group.clone();
                            draft.phrases = group
                                .phrases
                                .iter()
                                .enumerate()
                                .filter(|(n, _)| !indexes.contains(n))
                                .map(|(_, word)| word.clone())
                                .collect();
                            core.write_vocabulary_group(Some(group), draft)?;
                        } else {
                            core.remove_vocabulary_entries(&ids)?;
                        }
                        Ok(())
                    },
                    |s, _, cx| {
                        s.vocabulary.selected.clear();
                        s.vocabulary.selecting = false;
                        s.toast(s.t("vocab.deleted"), false, cx);
                    },
                );
            },
        );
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
        } else if v.data.active.is_none() {
            let core = self.desktop.core.clone();
            let id = word.id.clone();
            let enabled = !word.enabled;
            self.work(
                cx,
                async move { Ok(core.set_vocabulary_enabled(&id, enabled)?) },
                |s, result, cx| {
                    if let Err(e) = result {
                        s.toast(e.to_string(), true, cx);
                    }
                },
            );
        } else {
            self.edit_word(index, w, cx);
        }
    }

    fn word_card(&self, index: usize, cx: &Context<Self>) -> Stateful<Div> {
        let v = &self.vocabulary;
        let word = &v.data.words[index];
        let id = word.id.clone();
        let p = self.p;
        let learned = word.note.as_deref() == Some(LEARNED_VOCAB_NOTE);
        let selected = v.selected.contains(&id);
        let hint = SharedString::from(format!(
            "{} · {}",
            word.phrase,
            self.t(if word.enabled {
                "vocab.tipDisabled"
            } else {
                "vocab.tipEnabled"
            })
        ));
        let group_name = SharedString::from(format!("vocab-card-{index}"));
        row()
            .id(("term", index))
            .group(group_name.clone())
            .w_0()
            .flex_1()
            .min_w_0()
            .gap(dp(8.))
            .rounded(radius::md())
            .h(dp(42.))
            .px(dp(12.))
            .cursor_pointer()
            .border_1()
            .border_color(if selected {
                p.blue
            } else {
                p.line.opacity(0.75)
            })
            .bg(if selected {
                p.subtle
            } else if word.enabled {
                p.bg
            } else {
                p.surface.opacity(0.85)
            })
            .hover(move |d| {
                d.bg(if selected { p.subtle } else { p.surface })
                    .border_color(if selected { p.blue } else { p.line })
            })
            .child(
                row()
                    .size(dp(16.))
                    .justify_center()
                    .flex_shrink_0()
                    .when_else(
                        v.selecting,
                        |d| d.child(p.check(selected)),
                        |d| {
                            d.child(icon(
                                if learned { "sparkle" } else { "feather" },
                                13.,
                                if word.enabled { p.muted } else { p.muted.opacity(0.6) },
                            ))
                        },
                    ),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(dp(13.))
                    .font_family(p.fonts.code)
                    .text_color(if word.enabled { p.text } else { p.muted })
                    .child(word.phrase.clone())
                    .when(!word.enabled, |d| d.line_through()),
            )
            .when(!v.selecting, |d| {
                d.when(word.hits > 0, |d| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .px(dp(6.))
                            .py(dp(1.5))
                            .rounded_full()
                            .bg(p.surface)
                            .child(p.numeric(word.hits.to_string(), 11., p.muted)),
                    )
                })
                .child(
                    p.tool_in(
                        ("edit-term", index),
                        "pencil",
                        self.t("vocab.edit"),
                        "vocab-grid",
                        Placement::Top,
                    )
                    .size(dp(22.))
                    .opacity(0.45)
                    .group_hover(group_name, |s| s.opacity(1.0))
                    .on_press(self.click(cx, move |s, w, cx| s.edit_word(index, w, cx))),
                )
            })
            .hover_label_in("vocab-grid", Placement::Top, hint)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, _, w, cx| s.remove_words([id.clone()].into(), w, cx)),
            )
            .on_press(cx.listener(move |s, e: &ClickEvent, w, cx| {
                s.word_action(index, e.modifiers().shift, w, cx)
            }))
    }

    pub(crate) fn vocab_escape(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.input_focused("search", w, cx) || !self.input_value("search", cx).is_empty() {
            self.reset_input("search");
            w.focus(&self.focus);
        } else if self.vocabulary.selecting {
            self.vocabulary.selecting = false;
            self.vocabulary.selected.clear();
        } else {
            return false;
        }
        cx.notify();
        true
    }
    pub fn vocabulary_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let search = self.input_search("search", self.t("vocab.searchPlaceholder"), w, cx);
        let query = self.input_value("search", cx).trim().to_lowercase();
        let v = &mut self.vocabulary;
        let avail = (self.size.width - 274.).max(200.);
        let columns = ((avail + 10.) / 206.).floor().clamp(1., 5.) as usize;
        if v.previous
            .as_ref()
            .is_none_or(|(q, f)| *q != query || *f != v.filter)
            || v.columns != columns
        {
            v.columns = columns;
            v.visible = v
                .data
                .words
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    let learned = r.note.as_deref() == Some(LEARNED_VOCAB_NOTE);
                    (v.filter == 0
                        || v.filter == 3
                        || v.filter == 1 && learned
                        || v.filter == 2 && !learned)
                        && (query.is_empty() || r.phrase.to_lowercase().contains(&query))
                })
                .map(|(i, _)| i)
                .collect();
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
                    0 => {
                        s.vocabulary.selecting = !s.vocabulary.selecting;
                        s.vocabulary.selected.clear();
                    }
                    1 => s.select_visible(),
                    2 => s.import_words(w, cx),
                    3 => s.group_editor(false, w, cx),
                    _ => s.delete_group(w, cx),
                }
                cx.notify();
            },
        );
        let segments = p.segments();
        let group_strip = segments
            .track()
            .child(
                p.control("new-group")
                    .named(self.t("vocabGroups.create"))
                    .hover_label(self.t("vocabGroups.create"))
                    .size(dp(26.))
                    .child(icon("plus", 14., p.ink))
                    .on_press(self.click(cx, |s, w, cx| s.group_editor(true, w, cx))),
            )
            .children(v.data.groups.iter().enumerate().rev().map(|(i, g)| {
                let id = g.id.clone();
                segments
                    .item(
                        ("group", i),
                        g.name.clone(),
                        v.data.active.as_ref() == Some(&id),
                    )
                    .max_w(dp(144.))
                    .overflow_hidden()
                    .on_press(self.click(cx, move |s, _, cx| s.choose_group(Some(id.clone()), cx)))
            }))
            .child(
                segments
                    .item(
                        "default-group",
                        self.t("vocabGroups.default"),
                        v.data.active.is_none(),
                    )
                    .on_press(self.click(cx, |s, _, cx| s.choose_group(None, cx))),
            );
        let segments = p.segments();
        let filters = segments.track().children((0..4).map(|i| {
            let active = v.filter == i;
            let label_key = match i {
                0 => "vocab.filter.all",
                1 => "vocab.filter.auto",
                2 => "vocab.filter.manual",
                _ => "",
            };
            let label = if i < 3 {
                self.t(label_key)
            } else {
                collect::collect_label(self.lang, "tab")
            };
            let glyph = match i {
                1 => Some("sparkle"),
                2 => Some("feather"),
                3 => Some("keyboard"),
                _ => None,
            };
            segments
                .option(("vocab-filter", i), label.clone(), active)
                .when_some(glyph, |d, glyph| {
                    d.child(icon(
                        glyph,
                        13.,
                        if active { p.text } else { p.muted },
                    ))
                })
                .child(label)
                .on_press(self.click(cx, move |s, _, cx| {
                    s.vocabulary.filter = i;
                    if i == 3 {
                        s.vocabulary.selecting = false;
                        s.vocabulary.selected.clear();
                    }
                    cx.notify();
                }))
        }));
        let wrap_filters = self.prefs.stacked_row_layout || self.size.width < 940.;
        let filters = Some(filters);
        let (inline, below) = if wrap_filters {
            (None, filters)
        } else {
            (filters, None)
        };
        let count_text = if query.is_empty() && (v.filter == 0 || v.filter == 3) {
            self.lang.number(v.data.words.len())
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
            .child(icon("plus", 14., white()))
            .on_press(self.click(cx, |s, w, cx| s.add_word(w, cx)));
        let toolbar = col()
            .flex_shrink_0()
            .gap(dp(10.))
            .child(
                row()
                    .gap(dp(10.))
                    .when(wrap_filters, |d| d.flex_wrap())
                    .justify_between()
                    .child(
                        row()
                            .gap(dp(10.))
                            .flex_1()
                            .min_w(dp(200.))
                            .child(
                                div()
                                    .w(dp(if self.size.width < 980. { 180. } else { 230. }))
                                    .flex_shrink_0()
                                    .child(search),
                            )
                            .children(inline),
                    )
                    .child(
                        row()
                            .id("groups")
                            .min_w_0()
                            .max_w(dp(380.))
                            .overflow_x_scroll()
                            .child(group_strip.flex_shrink_0()),
                    ),
            )
            .when_some(below, |d, filters| d.child(row().flex_none().child(filters)));
        let delete_min_w = p.text_width(
            w,
            self.lang.count("vocab.deleteSelected", 999),
            13.,
            FontWeight::MEDIUM,
        ) + 26.;
        let selection_bar = v.selecting.then(|| {
            let delete_text = self.lang.count("vocab.deleteSelected", v.selected.len());
            div().pt(dp(12.)).child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .gap(dp(8.))
                    .px(dp(12.))
                    .py(dp(8.))
                    .rounded(radius::md())
                    .bg(p.subtle)
                    .border_1()
                    .border_color(p.blue.opacity(0.28))
                    .child(
                        p.numeric(
                            self.lang.count("vocab.selectedCount", v.selected.len()),
                            13.,
                            p.ink,
                        )
                        .font_weight(FontWeight::MEDIUM),
                    )
                    .child(
                        row()
                            .gap(dp(8.))
                            .child(
                                p.button("select-terms", self.t("vocab.selectAllVisible"))
                                    .on_press(self.click(cx, |s, _, cx| {
                                        s.select_visible();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                p.control("delete-terms")
                                    .named(delete_text.clone())
                                    .h(dp(33.))
                                    .px(dp(12.))
                                    .min_w(dp(delete_min_w))
                                    .bg(p.surface)
                                    .child(
                                        p.numeric(delete_text, 13., p.red)
                                            .font_weight(FontWeight::MEDIUM),
                                    )
                                    .on_press(self.click(cx, |s, w, cx| {
                                        s.remove_words(s.vocabulary.selected.clone(), w, cx)
                                    })),
                            )
                            .child(
                                p.button("finish", self.t("vocab.doneSelecting"))
                                    .on_press(self.click(cx, |s, _, cx| {
                                        s.vocabulary.selected.clear();
                                        s.vocabulary.selecting = false;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
        });
        let learned_bar = (!v.selecting && v.filter == 1 && !v.visible.is_empty()).then(|| {
            div().pt(dp(12.)).child(
                row()
                    .justify_between()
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
                            .on_press(self.click(cx, |s, w, cx| {
                                s.remove_words(
                                    s.vocabulary
                                        .visible
                                        .iter()
                                        .map(|&i| s.vocabulary.data.words[i].id.clone())
                                        .collect(),
                                    w,
                                    cx,
                                );
                            })),
                    ),
            )
        });
        let page = col()
            .size_full()
            .gap(dp(12.))
            .child(
                row()
                    .items_start()
                    .gap(dp(10.))
                    .child(p.heading(
                        self.t("vocab.kicker"),
                        self.t("vocab.title"),
                        self.t("vocab.desc"),
                    ))
                    .child(
                        row()
                            .gap(dp(8.))
                            .flex_shrink_0()
                            .child(p.numeric_badge(count_text, 66.))
                            .child(add)
                            .child(tools),
                    ),
            )
            .child(
                col()
                    .flex_shrink_0()
                    .child(toolbar)
                    .child(crate::motion::Disclosure {
                        id: "vocab-selection-bar".into(),
                        body: selection_bar,
                    })
                    .child(crate::motion::Disclosure {
                        id: "vocab-learned-bar".into(),
                        body: learned_bar,
                    }),
            );
        if v.filter == 3 {
            return page.child(self.collect_view(&query, cx));
        }
        if v.visible.is_empty() {
            if v.loading && !v.loaded && v.error.is_none() {
                let skel_rows = crate::skeleton::fill_rows(
                    (self.size.height - 200.).max(300.),
                    50.,
                    6,
                    24,
                );
                return page.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .pt(dp(4.))
                        .child(crate::skeleton::card_grid_gapped(
                            "vocab-skel",
                            p,
                            columns,
                            columns * skel_rows,
                            42.,
                            10.,
                            8.,
                        )),
                );
            }
            if let Some(raw) = &v.error {
                return page.child(self.empty_failed(
                    "vocab-failed",
                    EmptySize::Page,
                    ErrorScope::Vocab,
                    raw,
                    v.loading,
                    self.click(cx, |s, _, cx| s.refresh_vocabulary(cx)),
                ));
            }
            let first_use = v.data.words.is_empty() && query.is_empty() && v.filter == 0;
            if first_use {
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
                return page.child(state);
            }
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
            let has_both = !query.is_empty() && v.filter != 0;
            let mut state = self
                .empty_state("vocab-no-results", EmptySize::Page, EmptyKind::NoResults, title)
                .description(self.t("emptyStates.noResults.vocabDesc"))
                .wireframe(Wireframe::NoResults)
                .primary(EmptyAction::new(
                    "clear-vocab-filter",
                    primary_label,
                    self.click(cx, move |s, _, cx| {
                        if has_both {
                            s.reset_input("search");
                        } else {
                            s.vocabulary.filter = 0;
                            s.reset_input("search");
                        }
                        cx.notify();
                    }),
                ));
            if has_both {
                state = state.secondary(EmptyAction::new(
                    "show-all-vocab",
                    self.t("emptyStates.showAll"),
                    self.click(cx, |s, _, cx| {
                        s.vocabulary.filter = 0;
                        s.reset_input("search");
                        cx.notify();
                    }),
                ));
            }
            return page.child(state);
        }
        let row_count = v.visible.len().div_ceil(columns);
        page.child(
            col()
                .hover_group("vocab-grid")
                .flex_1()
                .min_h_0()
                .child(
                    uniform_list(
                        "words",
                        row_count + 1,
                        cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                            range
                                .map(|row_index| {
                                    if row_index >= row_count {
                                        return row().w_full().h(dp(50.));
                                    }
                                    row()
                                        .w_full()
                                        .h(dp(50.))
                                        .gap(dp(10.))
                                        .children((0..columns).map(|offset| {
                                            if let Some(&i) = s
                                                .vocabulary
                                                .visible
                                                .get(row_index * columns + offset)
                                            {
                                                s.word_card(i, cx).into_any_element()
                                            } else {
                                                div().w_0().flex_1().min_w_0().into_any_element()
                                            }
                                        }))
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .track_scroll(v.scroll.clone())
                    .flex_1()
                    .min_h_0(),
                ),
        )
    }
    fn select_visible(&mut self) {
        let v = &mut self.vocabulary;
        v.selecting = true;
        v.selected
            .extend(v.visible.iter().map(|&i| v.data.words[i].id.clone()));
    }
}
