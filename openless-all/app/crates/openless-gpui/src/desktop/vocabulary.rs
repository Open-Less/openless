mod import;

use super::{Desktop, Dialog, Page};
use gpui::{
    Context, Div, Entity, MouseButton, Pixels, Point, ScrollStrategy, UniformListScrollHandle,
    Window, anchored, deferred, div, prelude::*, px, uniform_list,
};
use gpui_component::input::{Input, InputState};
use openless_core::{CorrectionRule, DictionaryEntry, VocabPreset};
use std::collections::HashSet;

#[derive(Clone)]
pub(super) enum Editor {
    Add(Option<String>),
    Import(Option<String>),
    Word(Option<VocabPreset>, String, String),
    Remove(Option<VocabPreset>, HashSet<String>),
    Group(Option<VocabPreset>),
    DeleteGroup(VocabPreset),
    Rule(CorrectionRule),
    RemoveRules(Vec<String>),
}

impl Editor {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Add(_) => "vocab.newWordTitle",
            Self::Import(_) => "vocabGroups.import",
            Self::Word(..) => "vocab.editTitle",
            Self::Remove(..) | Self::RemoveRules(_) => "common.delete",
            Self::Group(None) => "vocabGroups.create",
            Self::Group(Some(_)) => "vocabGroups.edit",
            Self::DeleteGroup(_) => "vocabGroups.delete",
            Self::Rule(_) => "vocab.edit",
        }
    }

    pub fn deleting(&self) -> bool {
        matches!(
            self,
            Self::Remove(..) | Self::DeleteGroup(_) | Self::RemoveRules(_)
        )
    }

    pub fn multiline(&self) -> bool {
        matches!(self, Self::Import(_))
    }
}

#[derive(Default)]
pub(super) struct Workspace {
    filter: usize,
    selecting: bool,
    selected: HashSet<String>,
    anchor: Option<String>,
    hold: Option<gpui::Task<()>>,
    held: Option<String>,
    menu: Option<(String, Point<Pixels>)>,
    scroll: UniformListScrollHandle,
    extra: Option<Entity<InputState>>,
    templates: HashSet<String>,
    sheets: Vec<import::Sheet>,
    sheet: usize,
    file_request: u64,
    reading_file: bool,
    file_error: bool,
    file_name: Option<String>,
    column: usize,
    skip_header: bool,
    json: bool,
}

impl Workspace {
    pub fn reset_search(&mut self) {
        self.menu = None;
        self.hold = None;
        self.anchor = None;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    pub fn close_layer(&mut self) -> bool {
        if self.menu.take().is_some() {
            return true;
        }
        if self.selecting {
            self.selecting = false;
            self.selected.clear();
            return true;
        }
        false
    }

    pub fn reconcile(&mut self, words: &[DictionaryEntry]) {
        if self.selected.is_empty() {
            return;
        }
        let available = words.iter().map(|w| &w.id).collect::<HashSet<_>>();
        self.selected.retain(|id| available.contains(id));
        if self.selected.is_empty() {
            self.selecting = false;
        }
    }

    fn cancel_file(&mut self) {
        self.file_request = self.file_request.wrapping_add(1);
        self.reading_file = false;
        self.file_error = false;
        self.file_name = None;
        self.sheets.clear();
        self.sheet = 0;
    }

    fn select_sheet(&mut self, index: usize) {
        self.sheet = index;
        self.column = self
            .sheets
            .get(index)
            .map_or(0, import::Sheet::first_column);
    }

    pub fn finish_editor(&mut self) {
        self.extra = None;
        self.templates.clear();
        self.cancel_file();
        self.json = false;
        self.column = 0;
        self.skip_header = false;
    }
}

fn learned(word: &DictionaryEntry) -> bool {
    word.note.as_deref() == Some("从手改中自动收集")
}

fn learned_rule(rule: &CorrectionRule) -> bool {
    rule.source == openless_core::types::RuleSource::Learned
}

impl Desktop {
    fn current_group(&self) -> Option<&VocabPreset> {
        self.data
            .groups
            .iter()
            .find(|g| Some(&g.id) == self.data.active_group.as_ref())
    }

    pub(super) fn group_header(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let mut groups = self
            .row()
            .id("groups")
            .overflow_x_scroll()
            .gap(px(3. * s))
            .flex_shrink()
            .rounded(px(13. * s))
            .bg(self.colors.card)
            .p(px(3. * s));
        for (i, group) in std::iter::once(None)
            .chain(self.data.groups.iter().map(Some))
            .enumerate()
        {
            let name = group.map_or_else(|| self.t("vocabGroups.default"), |g| g.name.clone());
            let id = group.map(|g| g.id.clone());
            let active = id == self.data.active_group;
            groups = groups.child(
                self.button(("group", i), name, cx, move |view, _, cx| {
                    if !active {
                        let backend = view.backend.clone();
                        let id = id.clone();
                        view.perform(cx, async move {
                            backend.set_active_vocabulary_group(id.as_deref())?;
                            Ok(())
                        });
                    }
                })
                .min_h(px(26. * s))
                .text_size(px(12. * s))
                .text_color(self.colors.subtle)
                .when(active, |tab| {
                    tab.bg(self.colors.active).text_color(self.colors.ink)
                }),
            );
        }
        self.row()
            .max_w(gpui::relative(0.76))
            .justify_end()
            .child(groups)
            .child(self.icon_button(
                "new-group",
                "plus",
                self.t("vocabGroups.create"),
                cx,
                |view, window, cx| {
                    view.present(Dialog::Dictionary(Editor::Group(None)), window, cx);
                },
            ))
            .when(self.current_group().is_some(), |row| {
                row.child(self.icon_button(
                    "edit-group",
                    "pencil",
                    self.t("vocabGroups.edit"),
                    cx,
                    |view, window, cx| {
                        view.present(
                            Dialog::Dictionary(Editor::Group(view.current_group().cloned())),
                            window,
                            cx,
                        );
                    },
                ))
                .child(self.icon_button(
                    "delete-group",
                    "trash",
                    self.t("vocabGroups.delete"),
                    cx,
                    |view, window, cx| {
                        if let Some(group) = view.current_group().cloned() {
                            view.present(
                                Dialog::Dictionary(Editor::DeleteGroup(group)),
                                window,
                                cx,
                            );
                        }
                    },
                ))
            })
    }

    pub(super) fn dictionary(&self, window: &Window, cx: &Context<Self>) -> Div {
        if self.page == Page::Corrections {
            return self.corrections(cx);
        }
        let s = self.scale();
        let width = f32::from(window.viewport_size().width) / s;
        let content = width - if width < 800. { 108. } else { 274. };
        let columns = 1 + [350., 520., 690., 850.]
            .iter()
            .filter(|&&min| content >= min)
            .count();
        let query = self.input.read(cx).value().trim().to_lowercase();
        let indexes = self
            .data
            .words
            .iter()
            .enumerate()
            .filter(|(_, word)| {
                (self.vocab.filter == 0 || (self.vocab.filter == 1) == learned(word))
                    && (query.is_empty() || word.phrase.to_lowercase().contains(&query))
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let mut toolbar = self
            .row()
            .flex_wrap()
            .child(
                div()
                    .min_w(px(128. * s))
                    .max_w(px(240. * s))
                    .flex_1()
                    .child(
                        Input::new(&self.input)
                            .prefix(crate::assets::icon("search"))
                            .cleanable(true),
                    ),
            )
            .child(
                self.button(
                    "new-word",
                    self.t("vocab.newWord"),
                    cx,
                    |view, window, cx| {
                        view.present(
                            Dialog::Dictionary(Editor::Add(view.data.active_group.clone())),
                            window,
                            cx,
                        );
                    },
                )
                .bg(self.colors.ink)
                .text_color(self.colors.surface)
                .child(crate::assets::icon("plus").size(px(14. * s))),
            )
            .child(self.icon_button(
                "import",
                "upload",
                self.t("vocabGroups.import"),
                cx,
                |view, window, cx| {
                    view.present(
                        Dialog::Dictionary(Editor::Import(view.data.active_group.clone())),
                        window,
                        cx,
                    );
                },
            ))
            .child(self.icon_button(
                "export",
                "download",
                self.t("style.pack.exportShort"),
                cx,
                |view, _, cx| view.export_words(cx),
            ))
            .child(div().flex_1());
        if self.data.active_group.is_none() {
            let mut filters = self
                .row()
                .gap_0()
                .p(px(3. * s))
                .bg(self.colors.card)
                .rounded(px(12. * s));
            for (i, key) in [
                "vocab.filter.all",
                "vocab.filter.auto",
                "vocab.filter.manual",
            ]
            .into_iter()
            .enumerate()
            {
                filters = filters.child(
                    self.button(key, self.t(key), cx, move |view, _, cx| {
                        view.vocab.filter = i;
                        view.vocab.reset_search();
                        cx.notify();
                    })
                    .text_size(px(12. * s))
                    .text_color(self.colors.subtle)
                    .when(self.vocab.filter == i, |btn| {
                        btn.bg(self.colors.active).text_color(self.colors.ink)
                    }),
                );
            }
            toolbar = toolbar.child(filters);
        }
        toolbar = toolbar.child(self.button(
            "select",
            self.t(if self.vocab.selecting {
                "vocab.doneSelecting"
            } else {
                "vocab.selecting"
            }),
            cx,
            |view, _, cx| {
                view.vocab.selecting ^= true;
                view.vocab.selected.clear();
                cx.notify();
            },
        ));
        let mut page = div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(14. * s))
            .child(toolbar);
        if self.vocab.selecting {
            let ids = indexes
                .iter()
                .map(|i| self.data.words[*i].id.clone())
                .collect::<Vec<_>>();
            let count = self.vocab.selected.len().to_string();
            page = page.child(
                self.row()
                    .flex_wrap()
                    .child(self.label(self.t("vocab.selectedCount").replace("{{count}}", &count)))
                    .child(self.button(
                        "select-visible",
                        self.t("vocab.selectAllVisible"),
                        cx,
                        move |view, _, cx| {
                            view.vocab.selected.extend(ids.iter().cloned());
                            cx.notify();
                        },
                    ))
                    .child(
                        self.button(
                            "delete-selected",
                            self.t("vocab.deleteSelected").replace("{{count}}", &count),
                            cx,
                            |view, window, cx| {
                                if !view.vocab.selected.is_empty() {
                                    view.present(
                                        Dialog::Dictionary(Editor::Remove(
                                            view.current_group().cloned(),
                                            view.vocab.selected.clone(),
                                        )),
                                        window,
                                        cx,
                                    );
                                }
                            },
                        )
                        .text_color(gpui::rgb(0xef4444)),
                    ),
            );
        } else if self.vocab.filter == 1 && !indexes.is_empty() {
            page = page.child(self.row().child(self.button(
                "clear-learned",
                self.t("vocab.removeAllLearned"),
                cx,
                |view, window, cx| {
                    let ids = view
                        .data
                        .words
                        .iter()
                        .filter(|word| learned(word))
                        .map(|word| word.id.clone())
                        .collect();
                    view.present(Dialog::Dictionary(Editor::Remove(None, ids)), window, cx);
                },
            )));
        }
        if indexes.is_empty() {
            return page.child(
                self.card()
                    .items_center()
                    .justify_center()
                    .flex_1()
                    .child(
                        crate::assets::icon("vocab")
                            .size(px(32. * s))
                            .text_color(self.colors.subtle),
                    )
                    .child(self.label(self.t(if self.loading {
                        "common.loading"
                    } else if self.data.words.is_empty() {
                        "vocab.empty"
                    } else {
                        "vocab.searchEmpty"
                    }))),
            );
        }
        let indexes = std::rc::Rc::new(indexes);
        let grid = uniform_list(
            "word-grid",
            indexes.len().div_ceil(columns),
            cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|row| {
                        let mut line = view.row().gap(px(10. * s)).h(px(48. * s)).pb(px(10. * s));
                        for col in 0..columns {
                            let pos = row * columns + col;
                            if let Some(word) =
                                indexes.get(pos).and_then(|i| view.data.words.get(*i))
                            {
                                line = line.child(view.word_card(word, pos, indexes.clone(), cx));
                            } else {
                                line = line.child(div().flex_1());
                            }
                        }
                        line
                    })
                    .collect()
            }),
        )
        .track_scroll(self.vocab.scroll.clone())
        .size_full();
        page = page.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(div().absolute().inset_0().child(grid)),
        );
        if let Some((id, position)) = &self.vocab.menu {
            if let Some(word) = self.data.words.iter().find(|w| &w.id == id) {
                page = page.child(
                    deferred(
                        anchored()
                            .position(*position)
                            .snap_to_window()
                            .child(self.word_menu(word, cx)),
                    )
                    .with_priority(2),
                );
            }
        }
        page
    }

    fn word_card(
        &self,
        word: &DictionaryEntry,
        index: usize,
        indexes: std::rc::Rc<Vec<usize>>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let s = self.scale();
        let colors = self.colors;
        let selected = self.vocab.selected.contains(&word.id);
        let id = word.id.clone();
        let context = id.clone();
        let focus = id.clone();
        let press = id.clone();
        let edit = word.clone();
        let enabled = word.enabled;
        let hint = if enabled {
            word.phrase.clone()
        } else {
            format!("{} · {}", word.phrase, self.t("vocab.disabledWord"))
        };
        self.row()
            .id(("word", index))
            .tab_stop(true)
            .flex_1()
            .h_full()
            .gap(px(5. * s))
            .pl(px(8. * s))
            .pr(px(4. * s))
            .rounded(px(12. * s))
            .bg(if enabled {
                colors.surface
            } else {
                colors.muted
            })
            .cursor_pointer()
            .border_1()
            .border_color(colors.line)
            .when(selected, |node| {
                node.border_color(colors.accent)
                    .bg(colors.accent.opacity(0.12))
            })
            .hover(move |node| node.bg(colors.card).border_color(colors.bar).shadow_sm())
            .focus(move |node| node.border_color(colors.accent))
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(hint.clone()).build(window, cx)
            })
            .child(
                crate::assets::icon(if learned(word) { "sparkle" } else { "feather" })
                    .size(px(14. * s))
                    .text_color(colors.faint),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .font_family("monospace")
                    .text_size(px(13. * s))
                    .truncate()
                    .when(!enabled, |node| node.text_color(colors.faint))
                    .child(word.phrase.clone()),
            )
            .when(self.data.active_group.is_none(), |row| {
                row.child(self.label(word.hits.to_string()).text_color(colors.faint))
            })
            .when(!self.vocab.selecting, |row| {
                row.child(self.icon_button(
                    "edit",
                    "pencil",
                    self.t("vocab.edit"),
                    cx,
                    move |view, window, cx| {
                        if view.vocab.held.take().is_none() {
                            view.present(
                                Dialog::Dictionary(Editor::Word(
                                    view.current_group().cloned(),
                                    edit.id.clone(),
                                    edit.phrase.clone(),
                                )),
                                window,
                                cx,
                            );
                        }
                    },
                ))
            })
            .when(selected, |row| {
                row.child(crate::assets::icon("check").text_color(colors.accent))
            })
            .on_key_down(
                cx.listener(move |view, event: &gpui::KeyDownEvent, window, cx| {
                    let key = &event.keystroke;
                    if key.key == "contextmenu" || (key.key == "f10" && key.modifiers.shift) {
                        view.vocab.menu = Some((focus.clone(), window.mouse_position()));
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |view, event: &gpui::MouseDownEvent, _, cx| {
                    view.vocab.menu = Some((context.clone(), event.position));
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, event: &gpui::MouseDownEvent, _, cx| {
                    let id = press.clone();
                    let start = event.position;
                    view.vocab.held = None;
                    view.vocab.hold = Some(cx.spawn(async move |view, cx| {
                        gpui::Timer::after(std::time::Duration::from_millis(500)).await;
                        let _ = view.update(cx, |view, cx| {
                            view.vocab.held = Some(id.clone());
                            view.vocab.menu = Some((id, start));
                            cx.notify();
                        });
                    }));
                }),
            )
            .on_hover(cx.listener(|view, inside: &bool, _, _| {
                if !inside {
                    view.vocab.hold = None;
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|view, _, _, _| view.vocab.hold = None),
            )
            .on_click(
                cx.listener(move |view, event: &gpui::ClickEvent, window, cx| {
                    view.vocab.hold = None;
                    if view.vocab.held.take().as_ref() == Some(&id) {
                        return;
                    }
                    if view.vocab.selecting {
                        let anchor = view.vocab.anchor.as_ref().and_then(|anchor| {
                            indexes.iter().position(|i| {
                                view.data.words.get(*i).is_some_and(|w| &w.id == anchor)
                            })
                        });
                        if let Some(start) = anchor.filter(|_| event.modifiers().shift) {
                            for i in &indexes[start.min(index)..=start.max(index)] {
                                if let Some(word) = view.data.words.get(*i) {
                                    view.vocab.selected.insert(word.id.clone());
                                }
                            }
                        } else if !view.vocab.selected.remove(&id) {
                            view.vocab.selected.insert(id.clone());
                        }
                        view.vocab.anchor = Some(id.clone());
                    } else if view.data.active_group.is_none() {
                        let backend = view.backend.clone();
                        let id = id.clone();
                        view.perform(cx, async move {
                            backend.set_vocabulary_enabled(&id, !enabled)?;
                            Ok(())
                        });
                    } else {
                        view.vocab.menu = Some((id.clone(), window.mouse_position()));
                    }
                    cx.notify();
                }),
            )
    }

    fn word_menu(&self, word: &DictionaryEntry, cx: &Context<Self>) -> impl IntoElement {
        let mut menu = self
            .card()
            .id("word-actions")
            .occlude()
            .shadow_lg()
            .p_1()
            .gap_0()
            .rounded_md()
            .on_mouse_down_out(cx.listener(|view, _, _, cx| {
                view.vocab.menu = None;
                cx.notify();
            }));
        for (action, key) in [
            ("edit", "vocab.edit"),
            (
                "toggle",
                if word.enabled {
                    "vocab.tipDisabled"
                } else {
                    "vocab.tipEnabled"
                },
            ),
            ("copy", "common.copy"),
            ("select", "vocab.selecting"),
            ("delete", "common.delete"),
        ] {
            if action == "toggle" && self.current_group().is_some() {
                continue;
            }
            let word = word.clone();
            menu = menu.child(
                self.button(action, self.t(key), cx, move |view, window, cx| {
                    view.vocab.menu = None;
                    let id = word.id.clone();
                    match action {
                        "edit" => view.present(
                            Dialog::Dictionary(Editor::Word(
                                view.current_group().cloned(),
                                id,
                                word.phrase.clone(),
                            )),
                            window,
                            cx,
                        ),
                        "delete" => view.present(
                            Dialog::Dictionary(Editor::Remove(
                                view.current_group().cloned(),
                                HashSet::from([id]),
                            )),
                            window,
                            cx,
                        ),
                        "toggle" => {
                            let backend = view.backend.clone();
                            let enabled = !word.enabled;
                            view.perform(cx, async move {
                                backend.set_vocabulary_enabled(&id, enabled)?;
                                Ok(())
                            });
                        }
                        "copy" => view.copy(word.phrase.clone(), cx),
                        _ => {
                            view.vocab.selecting = true;
                            view.vocab.selected.insert(id);
                        }
                    }
                    cx.notify();
                })
                .justify_start()
                .when(action == "delete", |b| b.text_color(gpui::rgb(0xef4444))),
            );
        }
        menu
    }

    fn corrections(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let mut page = div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .gap(px(12. * s))
            .child(self.form("common.add", cx))
            .child(self.label(self.t("vocab.corrections.tip")));
        for (i, (id, pattern, replacement)) in self.data.suggestions.iter().enumerate() {
            let mut suggestion = self
                .row()
                .id(("suggestion", i))
                .child(self.label(self.t("vocab.corrections.suggestTitle")))
                .child(
                    div()
                        .flex_1()
                        .truncate()
                        .child(format!("{pattern} → {replacement}")),
                );
            for (key, accept) in [
                ("vocab.corrections.suggestAccept", true),
                ("vocab.corrections.suggestDismiss", false),
            ] {
                let id = id.clone();
                suggestion =
                    suggestion.child(self.button(key, self.t(key), cx, move |view, _, cx| {
                        let id = id.clone();
                        let backend = view.backend.clone();
                        view.perform(cx, async move {
                            if accept {
                                backend.accept_pending_correction(&id)?;
                            } else {
                                backend.reject_pending_correction(&id);
                            }
                            Ok(())
                        });
                    }));
            }
            page = page.child(suggestion);
        }
        let learned: Vec<_> = self
            .data
            .rules
            .iter()
            .filter(|r| learned_rule(r))
            .map(|r| r.id.clone())
            .collect();
        let only_learned = self.vocab.filter == 1 && !learned.is_empty();
        if !learned.is_empty() {
            page = page.child(
                self.row()
                    .flex_wrap()
                    .child(
                        self.button(
                            "only-learned",
                            self.t("vocab.corrections.onlyLearned")
                                .replace("{{count}}", &learned.len().to_string()),
                            cx,
                            move |view, _, cx| {
                                view.vocab.filter = usize::from(!only_learned);
                                view.vocab.reset_search();
                                cx.notify();
                            },
                        )
                        .when(only_learned, |b| {
                            b.bg(self.colors.active).child(crate::assets::icon("check"))
                        }),
                    )
                    .child(self.button(
                        "remove-learned",
                        self.t("vocab.corrections.removeAllLearned"),
                        cx,
                        move |view, window, cx| {
                            view.present(
                                Dialog::Dictionary(Editor::RemoveRules(learned.clone())),
                                window,
                                cx,
                            );
                        },
                    )),
            );
        }
        let query = self.input.read(cx).value().trim().to_lowercase();
        let indexes = self
            .data
            .rules
            .iter()
            .enumerate()
            .filter(|(_, rule)| {
                (!only_learned || learned_rule(rule))
                    && (query.is_empty()
                        || rule.pattern.to_lowercase().contains(&query)
                        || rule.replacement.to_lowercase().contains(&query))
            })
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        if indexes.is_empty() {
            return page.child(self.label(self.t(if self.loading {
                "common.loading"
            } else {
                "vocab.corrections.empty"
            })));
        }
        let rows = uniform_list(
            "correction-rules",
            indexes.len(),
            cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| {
                        let rule = view.data.rules.get(*indexes.get(i)?)?;
                        let edit = rule.clone();
                        let toggle = rule.id.clone();
                        let delete = rule.id.clone();
                        let enabled = rule.enabled;
                        Some(
                            view.row()
                                .id(("correction", i))
                                .h(px(52. * s))
                                .px(px(12. * s))
                                .border_b_1()
                                .border_color(view.colors.line)
                                .child(div().flex_1().truncate().child(rule.pattern.clone()))
                                .child(
                                    crate::assets::icon("arrowRight")
                                        .text_color(view.colors.subtle),
                                )
                                .child(div().flex_1().truncate().child(rule.replacement.clone()))
                                .when(learned_rule(rule), |row| {
                                    row.child(view.label(view.t("vocab.corrections.learnedBadge")))
                                })
                                .child(
                                    view.row()
                                        .id("enabled")
                                        .tab_stop(true)
                                        .w(px(34. * s))
                                        .h(px(20. * s))
                                        .p(px(3. * s))
                                        .rounded_full()
                                        .cursor_pointer()
                                        .bg(view.colors.bar)
                                        .when(enabled, |node| {
                                            node.bg(view.colors.accent).justify_end()
                                        })
                                        .child(
                                            div()
                                                .rounded_full()
                                                .size(px(14. * s))
                                                .bg(gpui::rgb(0xffffff)),
                                        )
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            let backend = view.backend.clone();
                                            let id = toggle.clone();
                                            view.perform(cx, async move {
                                                backend
                                                    .set_correction_rule_enabled(&id, !enabled)?;
                                                Ok(())
                                            });
                                        })),
                                )
                                .child(view.icon_button(
                                    "edit",
                                    "pencil",
                                    view.t("vocab.edit"),
                                    cx,
                                    move |view, window, cx| {
                                        view.present(
                                            Dialog::Dictionary(Editor::Rule(edit.clone())),
                                            window,
                                            cx,
                                        );
                                    },
                                ))
                                .child(view.icon_button(
                                    "delete",
                                    "trash",
                                    view.t("common.delete"),
                                    cx,
                                    move |view, window, cx| {
                                        view.present(
                                            Dialog::Delete(Page::Corrections, delete.clone()),
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                        )
                    })
                    .collect()
            }),
        )
        .track_scroll(self.vocab.scroll.clone())
        .size_full();
        page.child(
            div()
                .flex_1()
                .min_h_0()
                .relative()
                .child(div().absolute().inset_0().child(rows)),
        )
    }

    pub(super) fn prepare_dictionary(
        &mut self,
        editor: &Editor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.vocab.finish_editor();
        let extra = match editor {
            Editor::Group(group) => Some((
                group
                    .as_ref()
                    .map(|g| g.phrases.join("\n"))
                    .unwrap_or_default(),
                true,
            )),
            Editor::Rule(rule) => Some((rule.replacement.clone(), false)),
            _ => None,
        };
        if let Some((value, multiline)) = extra {
            self.vocab.extra = Some(cx.new(|cx| {
                let mut field = InputState::new(window, cx).multi_line(multiline);
                field.set_value(value, window, cx);
                field
            }));
        }
        match editor {
            Editor::Word(_, _, word) => Some(word.clone()),
            Editor::Group(group) => group.as_ref().map(|g| g.name.clone()),
            Editor::Rule(rule) => Some(rule.pattern.clone()),
            _ => None,
        }
    }

    pub(super) fn dictionary_panel(
        &self,
        editor: &Editor,
        mut panel: Div,
        cx: &Context<Self>,
    ) -> Div {
        let input = self.dialog_field.as_ref().unwrap();
        let s = self.scale();
        match editor {
            Editor::Group(_) => panel
                .child(self.label(self.t("vocabGroups.name")))
                .child(Input::new(input))
                .child(self.label(self.t("vocabGroups.lines")))
                .child(Input::new(self.vocab.extra.as_ref().unwrap()).h(px(180. * s))),
            Editor::Rule(_) => panel
                .child(Input::new(input))
                .child(self.label("↓"))
                .child(Input::new(self.vocab.extra.as_ref().unwrap()))
                .child(self.label(self.t("vocab.corrections.tip"))),
            Editor::DeleteGroup(group) => panel.child(
                self.t("vocabGroups.deleteConfirm")
                    .replace("{{name}}", &group.name),
            ),
            Editor::Remove(_, ids) => {
                let text = self
                    .data
                    .words
                    .iter()
                    .filter(|w| ids.contains(&w.id))
                    .take(10)
                    .map(|w| w.phrase.as_str())
                    .collect::<Vec<_>>()
                    .join(" · ");
                panel
                    .child(
                        self.t("vocab.deleteSelected")
                            .replace("{{count}}", &ids.len().to_string()),
                    )
                    .child(self.label(text).line_clamp(3))
            }
            Editor::RemoveRules(ids) => panel.child(format!(
                "{} ({})",
                self.t("vocab.corrections.removeAllLearned"),
                ids.len()
            )),
            Editor::Word(..) => panel.child(Input::new(input)),
            Editor::Add(_) => {
                panel = panel.child(self.label(self.t("vocab.newWordDesc"))).child(
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_x_hidden()
                        .child(Input::new(input).max_w_full()),
                );
                let mut items = self.row().flex_wrap();
                for (index, template) in self.data.templates.iter().enumerate() {
                    let key = template.id.clone();
                    let count = self
                        .t("vocab.newWordTemplateCount")
                        .replace("{{count}}", &template.phrases.len().to_string());
                    items = items.child(
                        self.button(
                            ("template", index),
                            format!("{} · {count}", template.name),
                            cx,
                            move |view, _, cx| {
                                if !view.vocab.templates.remove(&key) {
                                    view.vocab.templates.insert(key.clone());
                                }
                                cx.notify();
                            },
                        )
                        .when(self.vocab.templates.contains(&template.id), |b| {
                            b.bg(self.colors.active).text_color(self.colors.accent)
                        }),
                    );
                }
                panel.when(!self.data.templates.is_empty(), |node| {
                    node.child(self.label(self.t("vocab.newWordTemplates")))
                        .child(items)
                })
            }
            Editor::Import(_) => {
                let mut tabs = self.row().flex_wrap();
                for (mode, label) in [
                    (0, "vocabGroups.paste"),
                    (1, "vocabGroups.json"),
                    (2, "vocabGroups.file"),
                ] {
                    tabs = tabs.child(
                        self.button(label, self.t(label), cx, move |view, _, cx| {
                            if mode == 2 {
                                view.open_word_file(cx);
                            } else {
                                if view.pending {
                                    return;
                                }
                                view.vocab.cancel_file();
                                view.notice = None;
                                view.vocab.json = mode == 1;
                                cx.notify();
                            }
                        })
                        .when(
                            mode == if self.vocab.file_name.is_none()
                                && !self.vocab.reading_file
                                && !self.vocab.file_error
                            {
                                usize::from(self.vocab.json)
                            } else {
                                2
                            },
                            |btn| btn.bg(self.colors.active),
                        ),
                    );
                }
                panel = panel.child(tabs);
                if self.vocab.reading_file {
                    return panel.child(self.label(self.t("common.loading")));
                }
                if self.vocab.file_error {
                    return panel.child(self.label(self.t("vocabGroups.invalidFile")));
                }
                if let Some(sheet) = self.vocab.sheets.get(self.vocab.sheet) {
                    panel = panel.when_some(self.vocab.file_name.clone(), |panel, name| {
                        panel.child(self.label(name).truncate())
                    });
                    if self.vocab.sheets.len() > 1 {
                        let mut sheets = self.row().id("import-sheets").overflow_x_scroll();
                        for (index, item) in self.vocab.sheets.iter().enumerate() {
                            sheets = sheets.child(
                                self.button(
                                    ("sheet", index),
                                    item.name.clone(),
                                    cx,
                                    move |view, _, cx| {
                                        if view.pending {
                                            return;
                                        }
                                        view.vocab.select_sheet(index);
                                        view.notice = None;
                                        cx.notify();
                                    },
                                )
                                .when(index == self.vocab.sheet, |b| b.bg(self.colors.active)),
                            );
                        }
                        panel = panel
                            .child(self.label(self.t("vocabGroups.sheet")))
                            .child(sheets);
                    }
                    if !sheet.columns.is_empty() {
                        let mut columns = self.row().id("columns").overflow_x_scroll();
                        for (&i, cells) in &sheet.columns {
                            let mut title = self
                                .t("vocabGroups.columnNumber")
                                .replace("{{number}}", &(i + 1).to_string());
                            if let Some((0, header)) = cells.first() {
                                let label = header.trim().chars().take(32).collect::<String>();
                                if !label.is_empty() {
                                    title.push_str(&format!(" · {label}"));
                                }
                            }
                            columns = columns.child(
                                self.button(("column", i), title, cx, move |view, _, cx| {
                                    if view.pending {
                                        return;
                                    }
                                    view.vocab.column = i;
                                    view.notice = None;
                                    cx.notify();
                                })
                                .when(i == self.vocab.column, |b| b.bg(self.colors.active)),
                            );
                        }
                        panel = panel
                            .child(self.label(self.t("vocabGroups.column")))
                            .child(columns)
                            .child(
                                self.button(
                                    "skip-header",
                                    self.t("vocabGroups.skipHeader"),
                                    cx,
                                    |view, _, cx| {
                                        if view.pending {
                                            return;
                                        }
                                        view.vocab.skip_header ^= true;
                                        view.notice = None;
                                        cx.notify();
                                    },
                                )
                                .when(self.vocab.skip_header, |b| {
                                    b.child(crate::assets::icon("check"))
                                }),
                            );
                    }
                } else {
                    panel = panel.child(Input::new(input).h(px(165. * s)));
                }
                match self.import_words(&input.read(cx).value()) {
                    Ok((words, skipped)) => panel
                        .child(
                            self.label(
                                words
                                    .iter()
                                    .take(8)
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .join(" · "),
                            )
                            .line_clamp(2),
                        )
                        .child(
                            self.label(
                                self.t("vocabGroups.importSummary")
                                    .replace("{{added}}", &words.len().to_string())
                                    .replace("{{skipped}}", &skipped.to_string()),
                            ),
                        ),
                    Err(key) => panel.child(self.label(self.t(key))),
                }
            }
        }
    }

    fn import_words(&self, source: &str) -> Result<(Vec<String>, usize), &'static str> {
        if self.vocab.reading_file {
            return Err("common.loading");
        }
        if self.vocab.file_error {
            return Err("vocabGroups.invalidFile");
        }
        let mut existing = self
            .data
            .words
            .iter()
            .map(|word| word.phrase.trim().to_lowercase())
            .collect::<HashSet<_>>();
        let mut words = Vec::new();
        let mut add = |line: &str| {
            let phrase = line.trim();
            if !phrase.is_empty()
                && !phrase.contains(['\r', '\n'])
                && existing.insert(phrase.to_lowercase())
            {
                words.push(phrase.to_owned());
            }
        };
        let count = if let Some(sheet) = self.vocab.sheets.get(self.vocab.sheet) {
            for text in sheet.values(self.vocab.column, self.vocab.skip_header) {
                add(text);
            }
            sheet
                .row_count
                .saturating_sub(usize::from(self.vocab.skip_header))
        } else if self.vocab.json {
            if source.trim().is_empty() {
                return Ok((Vec::new(), 0));
            }
            let values = serde_json::from_str::<Vec<String>>(source)
                .map_err(|_| "vocabGroups.invalidJson")?;
            for value in &values {
                add(value);
            }
            values.len()
        } else {
            if source.contains('\t') {
                return Err("vocabGroups.invalidPaste");
            }
            let mut count = 0;
            for line in source.lines() {
                add(line);
                count += 1;
            }
            count
        };
        let skipped = count.saturating_sub(words.len());
        Ok((words, skipped))
    }

    fn open_word_file(&mut self, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let prompt = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.t("vocabGroups.file").into()),
        });
        self.vocab.file_request = self.vocab.file_request.wrapping_add(1);
        let request = self.vocab.file_request;
        let field = self.dialog_field.clone();
        self.vocab.reading_file = true;
        self.notice = None;
        cx.notify();
        let read = tokio::spawn(async move {
            let Some(path) = prompt.await??.and_then(|mut files| files.pop()) else {
                return Ok::<_, anyhow::Error>(None);
            };
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let sheets = tokio::task::spawn_blocking(move || import::read_file(&path)).await??;
            Ok(Some((name, sheets)))
        });
        cx.spawn(async move |view, cx| {
            let result = read.await;
            let _ = view.update(cx, |view, cx| {
                if field != view.dialog_field || request != view.vocab.file_request {
                    return;
                }
                view.vocab.reading_file = false;
                match result {
                    Ok(Ok(Some((name, sheets)))) => {
                        view.vocab.file_error = false;
                        view.vocab.file_name = Some(name);
                        view.vocab.sheets = sheets;
                        view.vocab.select_sheet(0);
                        view.vocab.skip_header = false;
                        view.notice = None;
                    }
                    Ok(Ok(None)) => {}
                    _ => {
                        view.vocab.cancel_file();
                        view.vocab.file_error = true;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn export_words(&mut self, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let words = self
            .data
            .words
            .iter()
            .map(|w| w.phrase.clone())
            .collect::<Vec<_>>();
        let config = self.backend.config();
        let prompt = cx.prompt_for_new_path(
            config.home_dir.as_deref().unwrap_or(&config.data_dir),
            Some("OpenLess.json"),
        );
        self.perform(cx, async move {
            use std::io::Write;
            let Some(path) = prompt.await?? else {
                return Ok(());
            };
            let content = match path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default()
                .to_lowercase()
                .as_str()
            {
                "csv" => words
                    .iter()
                    .map(|word| format!("\"{}\"\r\n", word.replace('"', "\"\"")))
                    .collect::<String>(),
                "txt" => words.join("\n"),
                _ => serde_json::to_string_pretty(&words)?,
            };
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            if let Err(error) = file
                .write_all(content.as_bytes())
                .and_then(|_| file.sync_all())
            {
                drop(file);
                let _ = std::fs::remove_file(&path);
                return Err(error.into());
            }
            Ok(())
        });
    }

    pub(super) fn save_dictionary(
        &mut self,
        editor: Editor,
        value: String,
        cx: &mut Context<Self>,
    ) {
        let extra = self
            .vocab
            .extra
            .as_ref()
            .map(|field| field.read(cx).value().to_string())
            .unwrap_or_default();
        let backend = self.backend.clone();
        if matches!(editor, Editor::Import(_)) && (self.vocab.reading_file || self.vocab.file_error)
        {
            return;
        }
        let value = if matches!(editor, Editor::Import(_)) {
            value
        } else {
            value.trim().to_owned()
        };
        let mut phrases = Vec::new();
        match &editor {
            Editor::Add(_) => {
                if !value.is_empty() {
                    phrases.push(value.clone());
                }
                for preset in &self.data.templates {
                    if self.vocab.templates.contains(&preset.id) {
                        phrases.extend(preset.phrases.clone());
                    }
                }
            }
            Editor::Import(_) => match self.import_words(&value) {
                Ok((words, _)) => phrases = words,
                Err(key) => {
                    self.notice = Some(self.t(key));
                    cx.notify();
                    return;
                }
            },
            _ => {}
        }
        if (matches!(editor, Editor::Add(_) | Editor::Import(_)) && phrases.is_empty())
            || (matches!(editor, Editor::Group(_) | Editor::Word(..)) && value.is_empty())
        {
            self.notice = Some(self.t("vocab.editEmpty"));
            cx.notify();
            return;
        }
        let failure = self.t("common.operationFailed");
        self.perform(cx, async move {
            match editor {
                Editor::Add(group) | Editor::Import(group) => {
                    backend.append_vocabulary_phrases(group.as_deref(), phrases)?;
                }
                Editor::Word(None, id, _) => backend.update_vocabulary_phrase(&id, value)?,
                Editor::Word(Some(group), _, original) => {
                    let mut draft = group.clone();
                    let Some(phrase) = draft.phrases.iter_mut().find(|phrase| **phrase == original)
                    else {
                        anyhow::bail!("{failure}");
                    };
                    *phrase = value;
                    backend.write_vocabulary_group(Some(group), draft)?;
                }
                Editor::Remove(Some(group), ids) => {
                    let mut draft = group.clone();
                    draft.phrases.retain(|phrase| !ids.contains(phrase));
                    backend.write_vocabulary_group(Some(group), draft)?;
                }
                Editor::Remove(None, ids) => {
                    for item in backend.list_vocabulary()? {
                        if ids.contains(&item.id) {
                            backend.remove_vocabulary(&item.id)?;
                        }
                    }
                }
                Editor::Group(group) => {
                    let id = group
                        .as_ref()
                        .map(|g| g.id.clone())
                        .unwrap_or_else(|| format!("user-{}", uuid::Uuid::new_v4()));
                    let draft = VocabPreset {
                        id,
                        name: value,
                        phrases: extra.lines().map(str::to_owned).collect(),
                    };
                    let creating = group.is_none();
                    let saved = backend.write_vocabulary_group(group, draft)?;
                    if creating {
                        backend.set_active_vocabulary_group(Some(&saved.id))?;
                    }
                }
                Editor::DeleteGroup(group) => {
                    let mut store = backend.list_vocabulary_presets()?;
                    anyhow::ensure!(store.custom.contains(&group), "{failure}");
                    store.custom.retain(|g| g.id != group.id);
                    if backend.vocabulary_groups()?.0.as_ref() == Some(&group.id) {
                        backend.set_active_vocabulary_group(None)?;
                    }
                    backend.save_vocabulary_presets(&store)?;
                }
                Editor::Rule(rule) => {
                    backend.save_correction_rule(
                        Some(&rule.id),
                        value,
                        extra,
                        Some(rule.enabled),
                    )?;
                }
                Editor::RemoveRules(ids) => {
                    for id in ids {
                        backend.remove_correction_rule(&id)?;
                    }
                }
            }
            Ok(())
        });
    }
}
