mod corrections;
mod editor;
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
}
