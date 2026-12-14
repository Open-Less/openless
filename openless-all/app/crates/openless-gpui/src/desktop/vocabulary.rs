mod import;

use super::components::{
    ActionMenuItem, ButtonSize, ButtonVariant, EmptyStateKind, PillSize, PillTone,
};
use super::theme::{RADIUS_CONTROL, RADIUS_PANEL};
use super::{Desktop, Dialog, Page};
use gpui::{
    Context, Corner, Div, Entity, FontWeight, MouseButton, Pixels, Point, ScrollStrategy,
    UniformListScrollHandle, Window, anchored, deferred, div, prelude::*, px, uniform_list,
};
use gpui_component::input::InputState;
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
        let selecting = self.vocab.selecting;
        let current = self.current_group().cloned();
        let active_group = self.data.active_group.clone();
        let mut items = vec![
            ActionMenuItem::new(
                "select-toggle",
                self.t(if selecting {
                    "vocab.doneSelecting"
                } else {
                    "vocab.selecting"
                }),
                |view, _, cx| {
                    view.vocab.selecting ^= true;
                    view.vocab.selected.clear();
                    cx.notify();
                },
            )
            .icon("line-list-checks"),
            ActionMenuItem::new("select-all", self.t("vocab.selectAllVisible"), |view, _, cx| {
                view.vocab.selecting = true;
                let query = view.input.read(cx).value().trim().to_lowercase();
                let ids = view
                    .data
                    .words
                    .iter()
                    .filter(|w| {
                        (view.vocab.filter == 0 || (view.vocab.filter == 1) == learned(w))
                            && (query.is_empty() || w.phrase.to_lowercase().contains(&query))
                    })
                    .map(|w| w.id.clone())
                    .collect::<Vec<_>>();
                view.vocab.selected.extend(ids);
                cx.notify();
            })
            .icon("check"),
            ActionMenuItem::new("import", self.t("vocabGroups.import"), move |view, window, cx| {
                view.present(
                    Dialog::Dictionary(Editor::Import(active_group.clone())),
                    window,
                    cx,
                );
            })
            .icon("upload")
            .divider_before(),
            ActionMenuItem::new("export", self.t("style.pack.exportShort"), |view, _, cx| {
                view.export_words(cx);
            })
            .icon("download"),
        ];
        if let Some(group) = current {
            let g_edit = group.clone();
            let g_del = group;
            items.push(
                ActionMenuItem::new("edit-group", self.t("vocabGroups.edit"), move |view, window, cx| {
                    view.present(Dialog::Dictionary(Editor::Group(Some(g_edit.clone()))), window, cx);
                })
                .icon("pencil")
                .divider_before(),
            );
            items.push(
                ActionMenuItem::new("delete-group", self.t("vocabGroups.delete"), move |view, window, cx| {
                    view.present(Dialog::Dictionary(Editor::DeleteGroup(g_del.clone())), window, cx);
                })
                .icon("trash")
                .danger(),
            );
        }
        div().child(self.ol_action_menu(
            "vocab-more",
            "more",
            36.0,
            Corner::TopRight,
            items,
            cx,
        ))
    }

    fn group_strip(&self, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let s = self.scale();
        let mut strip = self.segmented_track().flex_nowrap();
        strip = strip.child(self.ol_icon_button(
            "new-group",
            "plus",
            self.t("vocabGroups.create"),
            ButtonVariant::Ghost,
            ButtonSize::Sm,
            cx,
            |view, window, cx| {
                view.present(Dialog::Dictionary(Editor::Group(None)), window, cx);
            },
        ));
        for (i, group) in std::iter::once(None)
            .chain(self.data.groups.iter().map(Some))
            .enumerate()
        {
            let name = group.map_or_else(|| self.t("vocabGroups.default"), |g| g.name.clone());
            let id = group.map(|g| g.id.clone());
            let active = id == self.data.active_group;
            strip = strip.child(self.segmented_option(
                ("group", i),
                name,
                None,
                active,
                true,
                cx,
                move |view, _, cx| {
                    if !active {
                        let backend = view.backend.clone();
                        let id = id.clone();
                        view.perform(cx, async move {
                            backend.set_active_vocabulary_group(id.as_deref())?;
                            Ok(())
                        });
                    }
                },
            ));
        }
        div()
            .id("groups-scroll")
            .min_w_0()
            .max_w(px(460. * s))
            .overflow_x_scroll()
            .child(strip)
    }

    pub(super) fn dictionary(&self, window: &Window, cx: &Context<Self>) -> Div {
        if self.page == Page::Corrections {
            return self.corrections(cx);
        }
        let s = self.scale();
        let width = f32::from(window.viewport_size().width) / s;
        let content = width - if width < 720. { 108. } else { 274. };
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

        let left_actions = self
            .row()
            .gap(px(8. * s))
            .flex_shrink_0()
            .child(self.expanding_search("vocab-search", &self.input, self.search_open, cx))
            .child(self.ol_icon_button(
                "new-word",
                "plus",
                self.t("vocab.newWord"),
                ButtonVariant::Blue,
                ButtonSize::Md,
                cx,
                |view, window, cx| {
                    view.present(
                        Dialog::Dictionary(Editor::Add(view.data.active_group.clone())),
                        window,
                        cx,
                    );
                },
            ));

        let mut right_controls = self
            .row()
            .flex_wrap()
            .gap(px(10. * s))
            .child(self.group_strip(cx));

        if self.data.active_group.is_none() {
            let mut filters = self.segmented_track().flex_nowrap();
            for (i, key, icon) in [
                (0usize, "vocab.filter.all", None),
                (1, "vocab.filter.auto", Some("sparkle")),
                (2, "vocab.filter.manual", Some("feather")),
            ] {
                filters = filters.child(self.segmented_option(
                    key,
                    self.t(key),
                    icon,
                    self.vocab.filter == i,
                    true,
                    cx,
                    move |view, _, cx| {
                        view.vocab.filter = i;
                        view.vocab.reset_search();
                        cx.notify();
                    },
                ));
            }
            right_controls = right_controls.child(filters);
        }

        let toolbar = self
            .row()
            .flex_wrap()
            .justify_between()
            .gap(px(10. * s))
            .child(left_actions)
            .child(right_controls);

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
                    .gap(px(8. * s))
                    .child(self.pill(
                        self.t("vocab.selectedCount").replace("{{count}}", &count),
                        PillTone::Blue,
                        PillSize::Md,
                    ))
                    .child(self.ol_button(
                        "select-visible",
                        self.t("vocab.selectAllVisible"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        move |view, _, cx| {
                            view.vocab.selected.extend(ids.iter().cloned());
                            cx.notify();
                        },
                    ))
                    .child(self.ol_button(
                        "done-selecting",
                        self.t("vocab.doneSelecting"),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
                        cx,
                        |view, _, cx| {
                            view.vocab.selecting = false;
                            view.vocab.selected.clear();
                            cx.notify();
                        },
                    ))
                    .child(self.ol_button(
                        "delete-selected",
                        self.t("vocab.deleteSelected").replace("{{count}}", &count),
                        ButtonVariant::Danger,
                        ButtonSize::Sm,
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
                    )),
            );
        } else if self.vocab.filter == 1 && !indexes.is_empty() {
            page = page.child(
                self.row()
                    .gap(px(10. * s))
                    .child(self.label(
                        self.t("vocab.learnedSection")
                            .replace("{{count}}", &indexes.len().to_string()),
                    ))
                    .child(self.ol_button(
                        "clear-learned",
                        self.t("vocab.removeAllLearned"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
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
                    )),
            );
        }
        if indexes.is_empty() {
            let empty_title = if self.loading {
                self.t("common.loading")
            } else if !query.is_empty() {
                self.t("emptyStates.noResults.vocabSearchTitle")
                    .replace("{{query}}", &query)
            } else if self.vocab.filter != 0 {
                self.t("emptyStates.noResults.vocabFilterTitle")
            } else {
                self.t("emptyStates.firstUse.vocabTitle")
            };
            let empty_desc = if !self.loading && query.is_empty() && self.vocab.filter == 0 {
                self.t_opt("emptyStates.firstUse.vocabDesc")
                    .map(gpui::SharedString::from)
            } else if !self.loading {
                self.t_opt("emptyStates.noResults.vocabDesc")
                    .map(gpui::SharedString::from)
            } else {
                None
            };
            let action = if self.loading {
                None
            } else if !query.is_empty() || self.vocab.filter != 0 {
                Some(
                    self.ol_button(
                        "vocab-clear-filter",
                        self.t(if !query.is_empty() {
                            "emptyStates.clearSearch"
                        } else {
                            "emptyStates.clearFilters"
                        }),
                        ButtonVariant::Blue,
                        ButtonSize::Sm,
                        cx,
                        |view, window, cx| {
                            view.input
                                .update(cx, |state, cx| state.set_value("", window, cx));
                            view.vocab.filter = 0;
                            view.search_open = false;
                            cx.notify();
                        },
                    )
                    .into_any_element(),
                )
            } else {
                let mut btns = self.row().gap(px(8. * s)).child(self.ol_button_icon(
                    "empty-add-word",
                    "plus",
                    self.t_opt("emptyStates.firstUse.vocabAdd")
                        .unwrap_or_else(|| self.t("vocab.newWord")),
                    ButtonVariant::Blue,
                    ButtonSize::Sm,
                    cx,
                    |view, window, cx| {
                        view.present(
                            Dialog::Dictionary(Editor::Add(view.data.active_group.clone())),
                            window,
                            cx,
                        );
                    },
                ));
                if !self.data.templates.is_empty() {
                    btns = btns.child(self.ol_button(
                        "empty-browse-presets",
                        self.t("emptyStates.firstUse.vocabPreset"),
                        ButtonVariant::Secondary,
                        ButtonSize::Sm,
                        cx,
                        |view, window, cx| {
                            view.present(
                                Dialog::Dictionary(Editor::Add(view.data.active_group.clone())),
                                window,
                                cx,
                            );
                        },
                    ));
                }
                Some(btns.into_any_element())
            };
            if self.loading {
                let mut skel = div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(10. * s))
                    .pt(px(6. * s));
                for idx in 0..7 {
                    skel = skel.child(
                        div()
                            .w_full()
                            .h(px(if idx == 0 { 36. } else { 42. } * s))
                            .rounded(px(10. * s))
                            .bg(self.colors.surface_2),
                    );
                }
                return page.child(skel);
            }
            return page.child(self.empty_state_page(
                "vocab",
                EmptyStateKind::Normal,
                empty_title,
                empty_desc,
                action,
            ));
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
            .tab_index(0)
            .flex_1()
            .h_full()
            .gap(px(6. * s))
            .pl(px(10. * s))
            .pr(px(5. * s))
            .rounded(px(RADIUS_PANEL * s))
            .bg(if enabled {
                colors.surface
            } else {
                colors.surface_2
            })
            .cursor_pointer()
            .border_1()
            .border_color(colors.line)
            .when(selected, |node| {
                node.border_color(colors.blue).bg(colors.blue_soft)
            })
            .hover(move |node| {
                node.border_color(colors.line_strong)
                    .shadow(colors.shadow_sm())
            })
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
                    .overflow_hidden()
                    .whitespace_nowrap()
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
        let s = self.scale();
        let c = self.colors;
        let mut menu = div()
            .id("word-actions")
            .occlude()
            .min_w(px(164. * s))
            .p(px(4. * s))
            .rounded(px(RADIUS_PANEL * s))
            .bg(c.select_popover_bg)
            .border_1()
            .border_color(c.select_popover_border)
            .shadow(c.shadow_popover())
            .flex()
            .flex_col()
            .gap(px(2. * s))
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
            let danger = action == "delete";
            menu = menu.child(
                div()
                    .id(action)
                    .tab_index(0)
                    .w_full()
                    .px(px(10. * s))
                    .py(px(7. * s))
                    .rounded(px(RADIUS_CONTROL * s))
                    .text_size(px(12.5 * s))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if danger { c.err } else { c.ink })
                    .cursor_pointer()
                    .hover(move |st| st.bg(c.choice_hover_bg))
                    .child(self.t(key))
                    .on_click(cx.listener(move |view, _, window, cx| {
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
                    })),
            );
        }
        menu
    }

    fn corrections(&self, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let c = self.colors;
        let mut card = self.card().gap(px(12. * s)).child(self.form("common.add", cx));

        for (i, (id, pattern, replacement)) in self.data.suggestions.iter().enumerate() {
            let mut suggestion = self
                .inset_frame()
                .flex_row()
                .items_center()
                .gap(px(10. * s))
                .px(px(12. * s))
                .py(px(8. * s))
                .border_1()
                .border_color(c.line)
                .id(("suggestion", i))
                .child(self.pill(
                    self.t("vocab.corrections.suggestTitle"),
                    PillTone::Blue,
                    PillSize::Sm,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .font_family("monospace")
                        .text_size(px(12.5 * s))
                        .child(format!("{pattern} → {replacement}")),
                );
            for (key, accept) in [
                ("vocab.corrections.suggestAccept", true),
                ("vocab.corrections.suggestDismiss", false),
            ] {
                let id = id.clone();
                suggestion = suggestion.child(self.ol_button(
                    key,
                    self.t(key),
                    if accept {
                        ButtonVariant::Blue
                    } else {
                        ButtonVariant::Ghost
                    },
                    ButtonSize::Sm,
                    cx,
                    move |view, _, cx| {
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
                    },
                ));
            }
            card = card.child(suggestion);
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
            card = card.child(
                self.row()
                    .flex_wrap()
                    .gap(px(8. * s))
                    .child(self.ol_button(
                        "only-learned",
                        self.t("vocab.corrections.onlyLearned")
                            .replace("{{count}}", &learned.len().to_string()),
                        if only_learned {
                            ButtonVariant::Blue
                        } else {
                            ButtonVariant::Secondary
                        },
                        ButtonSize::Sm,
                        cx,
                        move |view, _, cx| {
                            view.vocab.filter = usize::from(!only_learned);
                            view.vocab.reset_search();
                            cx.notify();
                        },
                    ))
                    .child(self.ol_button(
                        "remove-learned",
                        self.t("vocab.corrections.removeAllLearned"),
                        ButtonVariant::Ghost,
                        ButtonSize::Sm,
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

        let rules: Vec<&CorrectionRule> = self
            .data
            .rules
            .iter()
            .filter(|rule| !only_learned || learned_rule(rule))
            .collect();

        if rules.is_empty() {
            if self.loading {
                card = card.child(self.label(self.t("common.loading")));
            } else {
                card = card.child(self.empty_state_card(
                    "arrowRight",
                    EmptyStateKind::Normal,
                    self.t_opt("emptyStates.firstUse.correctionsTitle")
                        .unwrap_or_else(|| self.t("vocab.corrections.empty")),
                    None,
                    None,
                ));
            }
        } else {
            let mut chips = div()
                .w_full()
                .flex()
                .flex_wrap()
                .gap(px(8. * s));
            for (i, rule) in rules.into_iter().enumerate() {
                let edit = rule.clone();
                let toggle_id = rule.id.clone();
                let delete_id = rule.id.clone();
                let enabled = rule.enabled;
                let mut chip = div()
                    .id(("correction", i))
                    .flex()
                    .items_center()
                    .gap(px(4. * s))
                    .pl(px(10. * s))
                    .pr(px(5. * s))
                    .py(px(4. * s))
                    .rounded(px(RADIUS_PANEL * s))
                    .border_1()
                    .border_color(c.line_strong)
                    .bg(if enabled { c.surface } else { c.surface_2 })
                    .when(!enabled, |el| el.opacity(0.55))
                    .child(
                        div()
                            .id(("corr-toggle", i))
                            .tab_index(0)
                            .px(px(4. * s))
                            .py(px(2. * s))
                            .rounded(px(8. * s))
                            .cursor_pointer()
                            .font_family("monospace")
                            .text_size(px(12. * s))
                            .text_color(c.ink)
                            .hover(move |st| st.bg(c.surface_2))
                            .child(format!("{} → {}", rule.pattern, rule.replacement))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let backend = view.backend.clone();
                                let id = toggle_id.clone();
                                view.perform(cx, async move {
                                    backend.set_correction_rule_enabled(&id, !enabled)?;
                                    Ok(())
                                });
                            })),
                    );
                if learned_rule(rule) {
                    chip = chip.child(self.pill(
                        self.t("vocab.corrections.learnedBadge"),
                        PillTone::Blue,
                        PillSize::Sm,
                    ));
                }
                chip = chip
                    .child(self.icon_button(
                        ("corr-edit", i),
                        "pencil",
                        self.t("vocab.edit"),
                        cx,
                        move |view, window, cx| {
                            view.present(
                                Dialog::Dictionary(Editor::Rule(edit.clone())),
                                window,
                                cx,
                            );
                        },
                    ))
                    .child(self.icon_button(
                        ("corr-del", i),
                        "close",
                        self.t("common.delete"),
                        cx,
                        move |view, window, cx| {
                            view.present(
                                Dialog::Delete(Page::Corrections, delete_id.clone()),
                                window,
                                cx,
                            );
                        },
                    ));
                chips = chips.child(chip);
            }
            card = card.child(chips);
        }

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("corrections-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pb(px(28. * s))
                    .flex()
                    .flex_col()
                    .child(card),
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
                .child(self.text_field(input))
                .child(self.label(self.t("vocabGroups.lines")))
                .child(
                    self.text_field(self.vocab.extra.as_ref().unwrap())
                        .multiline(180.),
                ),
            Editor::Rule(_) => panel
                .child(self.text_field(input))
                .child(self.label("↓"))
                .child(self.text_field(self.vocab.extra.as_ref().unwrap()))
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
            Editor::Word(..) => panel.child(self.text_field(input)),
            Editor::Add(_) => {
                panel = panel
                    .child(self.label(self.t("vocab.newWordDesc")))
                    .child(self.text_field(input).height(40.));
                let mut items = self.row().flex_wrap().gap(px(8. * s));
                for (index, template) in self.data.templates.iter().enumerate() {
                    let key = template.id.clone();
                    let active = self.vocab.templates.contains(&template.id);
                    let count = self
                        .t("vocab.newWordTemplateCount")
                        .replace("{{count}}", &template.phrases.len().to_string());
                    let display_name = if self.language() == "zh" {
                        template.name.clone()
                    } else {
                        match template.id.as_str() {
                            "programmer" | "ai-dev" | "programming" | "dev" => {
                                "Software & AI".into()
                            }
                            "product-design" | "product" | "design" => "Product & Design".into(),
                            "finance-ops" | "finance" => "Business & Finance".into(),
                            "medical" => "Medical".into(),
                            "legal" => "Legal".into(),
                            _ => template.name.clone(),
                        }
                    };
                    items = items.child(self.ol_button(
                        ("template", index),
                        format!("{display_name} · {count}"),
                        if active {
                            ButtonVariant::Blue
                        } else {
                            ButtonVariant::Secondary
                        },
                        ButtonSize::Sm,
                        cx,
                        move |view, _, cx| {
                            if !view.vocab.templates.remove(&key) {
                                view.vocab.templates.insert(key.clone());
                            }
                            cx.notify();
                        },
                    ));
                }
                panel.when(!self.data.templates.is_empty(), |node| {
                    node.child(
                        self.label(self.t("vocab.newWordTemplates"))
                            .mt(px(4. * s))
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(items)
                })
            }
            Editor::Import(_) => {
                let active_mode = if self.vocab.file_name.is_none()
                    && !self.vocab.reading_file
                    && !self.vocab.file_error
                {
                    usize::from(self.vocab.json)
                } else {
                    2
                };
                let mut tabs = self.segmented_track();
                for (mode, label) in [
                    (0, "vocabGroups.paste"),
                    (1, "vocabGroups.json"),
                    (2, "vocabGroups.file"),
                ] {
                    tabs = tabs.child(self.segmented_option(
                        label,
                        self.t(label),
                        None,
                        mode == active_mode,
                        true,
                        cx,
                        move |view, _, cx| {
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
                        },
                    ));
                }
                panel = panel.child(tabs);
                if self.vocab.reading_file {
                    return panel.child(self.label(self.t("common.loading")));
                }
                if self.vocab.file_error {
                    return panel.child(self.empty_state_row(
                        EmptyStateKind::Failed,
                        self.t("vocabGroups.invalidFile"),
                        None,
                    ));
                }
                if let Some(sheet) = self.vocab.sheets.get(self.vocab.sheet) {
                    panel = panel.when_some(self.vocab.file_name.clone(), |panel, name| {
                        panel.child(self.pill(name, PillTone::Default, PillSize::Md))
                    });
                    if self.vocab.sheets.len() > 1 {
                        let mut sheets = self.row().id("import-sheets").overflow_x_scroll();
                        for (index, item) in self.vocab.sheets.iter().enumerate() {
                            sheets = sheets.child(self.ol_button(
                                ("sheet", index),
                                item.name.clone(),
                                if index == self.vocab.sheet {
                                    ButtonVariant::Blue
                                } else {
                                    ButtonVariant::Secondary
                                },
                                ButtonSize::Sm,
                                cx,
                                move |view, _, cx| {
                                    if view.pending {
                                        return;
                                    }
                                    view.vocab.select_sheet(index);
                                    view.notice = None;
                                    cx.notify();
                                },
                            ));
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
                            columns = columns.child(self.ol_button(
                                ("column", i),
                                title,
                                if i == self.vocab.column {
                                    ButtonVariant::Blue
                                } else {
                                    ButtonVariant::Secondary
                                },
                                ButtonSize::Sm,
                                cx,
                                move |view, _, cx| {
                                    if view.pending {
                                        return;
                                    }
                                    view.vocab.column = i;
                                    view.notice = None;
                                    cx.notify();
                                },
                            ));
                        }
                        panel = panel
                            .child(self.label(self.t("vocabGroups.column")))
                            .child(columns)
                            .child(self.ol_button(
                                "skip-header",
                                self.t("vocabGroups.skipHeader"),
                                if self.vocab.skip_header {
                                    ButtonVariant::Blue
                                } else {
                                    ButtonVariant::Secondary
                                },
                                ButtonSize::Sm,
                                cx,
                                |view, _, cx| {
                                    if view.pending {
                                        return;
                                    }
                                    view.vocab.skip_header ^= true;
                                    view.notice = None;
                                    cx.notify();
                                },
                            ));
                    }
                } else {
                    panel = panel.child(self.text_field(input).multiline(165.));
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
                .create(true)
                .truncate(true)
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
        let reenable_existing =
            matches!(editor, Editor::Add(None)) && !self.vocab.templates.is_empty();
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
        if !editor.deleting() {
            self.pending_toast = Some(self.t("common.saved"));
        }
        self.perform(cx, async move {
            match editor {
                Editor::Add(group) | Editor::Import(group) => {
                    if group.is_none() && reenable_existing {
                        let targets: HashSet<String> =
                            phrases.iter().map(|p| p.trim().to_lowercase()).collect();
                        for item in backend.list_vocabulary()? {
                            if !item.enabled
                                && targets.contains(&item.phrase.trim().to_lowercase())
                            {
                                backend.set_vocabulary_enabled(&item.id, true)?;
                            }
                        }
                    }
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
