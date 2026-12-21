//! 「输入法收集」标签页：仿鸿蒙词典的折叠词库卡片体验。
//!
//! 顶部按词典/分类整库折叠展示（自动学习词库卡片 + 各专业词库整库卡片），
//! 点击卡片展开后再查看、编辑、停用或删除库内词条；支持添加新词与整库
//! 添加/移除专业词库。
use super::*;
use std::collections::HashMap;

/// Localized labels that are not yet present in the shared locale catalogs
/// (this change is scoped to the vocabulary module only).
pub(super) fn collect_label(lang: crate::locale::Language, key: &str) -> SharedString {
    let text = match (key, lang.code) {
        ("tab", "zh-CN") => "输入法收集",
        ("tab", "zh-TW") => "輸入法收集",
        ("tab", "ja") => "入力方式コレクション",
        ("tab", "ko") => "입력기 수집",
        ("tab", "es") => "Colección de entrada",
        ("tab", "fr") => "Collecte de saisie",
        ("tab", "de") => "Eingabemethode",
        ("tab", _) => "Input Method",
        ("learned", "zh-CN") => "自动学习词库",
        ("learned", "zh-TW") => "自動學習詞庫",
        ("learned", "ja") => "自動学習辞書",
        ("learned", "ko") => "자동 학습 사전",
        ("learned", "es") => "Diccionario aprendido",
        ("learned", "fr") => "Dictionnaire appris",
        ("learned", "de") => "Gelerntes Wörterbuch",
        ("learned", _) => "Learned dictionary",
        ("removed", "zh-CN") => "已移除",
        ("removed", "zh-TW") => "已移除",
        ("removed", "ja") => "削除済み",
        ("removed", "ko") => "제거됨",
        ("removed", "es") => "Eliminado",
        ("removed", "fr") => "Supprimé",
        ("removed", "de") => "Entfernt",
        ("removed", _) => "Removed",
        ("notImported", "zh-CN") => "该词库尚未导入，点击「整库导入」可一次添加全部词条。",
        ("notImported", "zh-TW") => "該詞庫尚未匯入，點擊「整庫匯入」可一次加入全部詞條。",
        ("notImported", _) => "This library has not been imported yet. Use Import whole library to add all its words at once.",
        ("removeHint", "zh-CN") => "将停用该词库，并移除当前词典里属于该词库的词条。",
        ("removeHint", "zh-TW") => "將停用該詞庫，並移除目前詞典裡屬於該詞庫的詞條。",
        ("removeHint", _) => "This disables the library and removes its words from the active dictionary.",
        _ => "",
    };
    text.into()
}

struct Library {
    id: String,
    name: SharedString,
    phrases: Vec<String>,
    builtin: bool,
    disabled: bool,
}

impl Workspace {
    /// Every professional library, including disabled builtins (so they can be
    /// re-imported) and user-defined vocab groups.
    fn collection_libraries(&self) -> Vec<Library> {
        let v = &self.vocabulary;
        let disabled: HashSet<&str> = v
            .data
            .preset_store
            .disabled_builtin_preset_ids
            .iter()
            .map(String::as_str)
            .collect();
        let overrides: HashMap<&str, &VocabPreset> = v
            .data
            .preset_store
            .overrides
            .iter()
            .map(|o| (o.id.as_str(), o))
            .collect();
        let mut libs = Vec::new();
        let mut builtin_ids = HashSet::new();
        for builtin in openless_core::builtin_vocab_presets() {
            builtin_ids.insert(builtin.id.clone());
            let source = overrides
                .get(builtin.id.as_str())
                .map(|o| (*o).clone())
                .unwrap_or_else(|| builtin.clone());
            let name = preset_label(&source, self.lang);
            let is_disabled = disabled.contains(builtin.id.as_str());
            libs.push(Library {
                id: builtin.id,
                name,
                phrases: source.phrases,
                builtin: true,
                disabled: is_disabled,
            });
        }
        for custom in &v.data.preset_store.custom {
            if builtin_ids.contains(&custom.id) {
                continue;
            }
            libs.push(Library {
                id: custom.id.clone(),
                name: custom.name.clone().into(),
                phrases: custom.phrases.clone(),
                builtin: false,
                disabled: false,
            });
        }
        libs
    }

    pub(super) fn collect_view(&self, query: &str, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let query = query.trim().to_lowercase();
        let word_index: HashMap<String, usize> = self
            .vocabulary
            .data
            .words
            .iter()
            .enumerate()
            .map(|(i, w)| (w.phrase.trim().to_lowercase(), i))
            .collect();
        let learned = self.collect_learned_card(&query, cx);
        let libraries = self.collection_libraries();
        let library_cards: Vec<AnyElement> = libraries
            .into_iter()
            .filter(|lib| {
                query.is_empty()
                    || lib.name.to_lowercase().contains(&query)
                    || lib
                        .phrases
                        .iter()
                        .any(|phrase| phrase.to_lowercase().contains(&query))
            })
            .map(|lib| {
                self.collect_library_card(lib, &query, &word_index, cx)
                    .into_any_element()
            })
            .collect();
        let mut library_section = col()
            .gap(dp(6.))
            .child(
                label(self.t("vocab.summary.library"), 15., p.text)
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(paragraph(self.t("vocab.summary.libraryHint"), 12.5, p.muted));
        if library_cards.is_empty() {
            library_section = library_section
                .child(paragraph(self.t("vocab.summary.emptySearch"), 13., p.muted));
        } else {
            library_section = library_section.child(col().gap(dp(8.)).children(library_cards));
        }
        div()
            .id("collect-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(col().gap(dp(14.)).child(learned).child(library_section))
    }

    fn collect_learned_card(&self, query: &str, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let v = &self.vocabulary;
        let key = "learned".to_owned();
        let open = v.collect_open.contains(&key);
        let total = v
            .data
            .words
            .iter()
            .filter(|w| w.note.as_deref() == Some(LEARNED_VOCAB_NOTE))
            .count();
        let indices: Vec<usize> = v
            .data
            .words
            .iter()
            .enumerate()
            .filter(|(_, w)| w.note.as_deref() == Some(LEARNED_VOCAB_NOTE))
            .filter(|(_, w)| query.is_empty() || w.phrase.to_lowercase().contains(query))
            .map(|(i, _)| i)
            .collect();
        let count_text = self
            .lang
            .fmt("vocab.summary.habitsCount", &[("count", total.to_string())]);
        let toggle_key = key.clone();
        let header = row()
            .id("collect-learned-header")
            .w_full()
            .px(dp(14.))
            .py(dp(12.))
            .gap(dp(10.))
            .cursor_pointer()
            .rounded(dp(14.))
            .hover(move |d| d.bg(p.surface))
            .child(icon(if open { "chevDown" } else { "chevRight" }, 15., p.muted))
            .child(icon("sparkle", 15., p.muted).flex_shrink_0())
            .child(
                col()
                    .min_w_0()
                    .flex_1()
                    .child(
                        row()
                            .gap(dp(8.))
                            .child(
                                label(collect_label(self.lang, "learned"), 14., p.text)
                                    .font_weight(FontWeight::MEDIUM),
                            )
                            .child(p.badge(count_text)),
                    )
                    .child(
                        label(self.t("vocab.summary.habitsHint"), 12., p.muted)
                            .overflow_hidden(),
                    ),
            )
            .child(
                p.button("collect-learned-add", self.t("vocab.newWord"))
                    .h(dp(30.))
                    .px(dp(10.))
                    .child(icon("plus", 13., p.ink))
                    .on_press(self.click(cx, |s, w, cx| s.add_word(w, cx))),
            )
            .on_press(self.click(cx, move |s, _, cx| {
                if !s.vocabulary.collect_open.remove(&toggle_key) {
                    s.vocabulary.collect_open.insert(toggle_key.clone());
                }
                cx.notify();
            }));
        let mut card = col()
            .id("collect-learned-card")
            .w_full()
            .rounded(dp(14.))
            .border_1()
            .border_color(p.line.opacity(0.65))
            .bg(p.bg)
            .overflow_hidden()
            .child(header);
        if open {
            let body = if indices.is_empty() {
                paragraph(
                    self.t(if query.is_empty() {
                        "vocab.summary.emptyHabits"
                    } else {
                        "vocab.summary.emptySearch"
                    }),
                    13.,
                    p.muted,
                )
                .into_any_element()
            } else {
                div()
                    .id("collect-learned-list")
                    .max_h(dp(340.))
                    .overflow_y_scroll()
                    .child(col().gap(dp(4.)).children(
                        indices
                            .iter()
                            .map(|&i| {
                                self.collect_word_row("learned", i, cx)
                                    .into_any_element()
                            })
                            .collect::<Vec<_>>(),
                    ))
                    .into_any_element()
            };
            card = card.child(col().px(dp(14.)).pb(dp(14.)).child(body));
        }
        card
    }

    fn collect_library_card(
        &self,
        lib: Library,
        query: &str,
        word_index: &HashMap<String, usize>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let p = self.p;
        let v = &self.vocabulary;
        let key = format!("lib:{}", lib.id);
        let open = v.collect_open.contains(&key);
        let present = lib
            .phrases
            .iter()
            .filter(|phrase| word_index.contains_key(&phrase.trim().to_lowercase()))
            .count();
        let visible: Vec<&String> = lib
            .phrases
            .iter()
            .filter(|phrase| query.is_empty() || phrase.to_lowercase().contains(query))
            .collect();
        let count_text = self
            .lang
            .fmt("vocab.summary.words", &[("count", lib.phrases.len().to_string())]);
        let toggle_key = key.clone();
        let mut actions = row()
            .gap(dp(6.))
            .flex_shrink_0()
            .flex_wrap()
            .justify_end();
        if present < lib.phrases.len() {
            let add_id = lib.id.clone();
            actions = actions.child(
                p.button(
                    SharedString::from(format!("collect-lib-add-{}", lib.id)),
                    self.t("vocab.summary.importLibrary"),
                )
                .h(dp(30.))
                .px(dp(10.))
                .child(icon("plus", 13., p.ink))
                .on_press(self.click(cx, move |s, _, cx| {
                    s.add_collection_library(add_id.clone(), cx)
                })),
            );
        }
        if present > 0 || !lib.builtin {
            let remove_id = lib.id.clone();
            actions = actions.child(
                p.button(
                    SharedString::from(format!("collect-lib-remove-{}", lib.id)),
                    self.t("vocab.summary.removeLibrary"),
                )
                .h(dp(30.))
                .px(dp(10.))
                .child(icon("trash", 13., p.red))
                .on_press(self.click(cx, move |s, w, cx| {
                    s.remove_collection_library(remove_id.clone(), w, cx)
                })),
            );
        }
        let header = row()
            .id(SharedString::from(format!("collect-lib-header-{}", lib.id)))
            .w_full()
            .px(dp(14.))
            .py(dp(12.))
            .gap(dp(10.))
            .cursor_pointer()
            .rounded(dp(14.))
            .hover(move |d| d.bg(p.surface))
            .child(icon(if open { "chevDown" } else { "chevRight" }, 15., p.muted))
            .child(
                icon(if lib.builtin { "vocab" } else { "folder" }, 15., p.muted)
                    .flex_shrink_0(),
            )
            .child(
                col()
                    .min_w_0()
                    .flex_1()
                    .gap(dp(2.))
                    .child(
                        row()
                            .gap(dp(6.))
                            .flex_wrap()
                            .child(
                                label(lib.name.clone(), 14., p.text)
                                    .font_weight(FontWeight::MEDIUM)
                                    .overflow_hidden(),
                            )
                            .child(p.badge(count_text))
                            .child(p.badge(self.t(if lib.builtin {
                                "vocab.summary.builtin"
                            } else {
                                "vocab.summary.custom"
                            }))),
                    )
                    .when(lib.disabled, |d| {
                        d.child(p.badge(collect_label(self.lang, "removed")))
                    }),
            )
            .child(actions)
            .on_press(self.click(cx, move |s, _, cx| {
                if !s.vocabulary.collect_open.remove(&toggle_key) {
                    s.vocabulary.collect_open.insert(toggle_key.clone());
                }
                cx.notify();
            }));
        let mut card = col()
            .id(SharedString::from(format!("collect-lib-card-{}", lib.id)))
            .w_full()
            .rounded(dp(14.))
            .border_1()
            .border_color(p.line.opacity(0.65))
            .bg(p.bg)
            .overflow_hidden()
            .child(header);
        if open {
            let mut body = col().px(dp(14.)).pb(dp(14.)).gap(dp(4.));
            if lib.disabled || present == 0 {
                body = body.child(paragraph(
                    collect_label(self.lang, "notImported"),
                    12.,
                    p.muted,
                ));
            }
            if visible.is_empty() {
                body = body.child(paragraph(self.t("vocab.summary.emptySearch"), 13., p.muted));
            } else {
                let scope = lib.id.clone();
                let rows: Vec<AnyElement> = visible
                    .iter()
                    .enumerate()
                    .map(|(offset, phrase)| {
                        if let Some(&index) = word_index.get(&phrase.trim().to_lowercase()) {
                            self.collect_word_row(&scope, index, cx).into_any_element()
                        } else {
                            self.collect_phrase_row(
                                format!("{scope}-{offset}"),
                                phrase.to_string(),
                                cx,
                            )
                            .into_any_element()
                        }
                    })
                    .collect();
                body = body.child(
                    div()
                        .id(SharedString::from(format!("collect-lib-list-{}", lib.id)))
                        .max_h(dp(360.))
                        .overflow_y_scroll()
                        .child(col().gap(dp(4.)).children(rows)),
                );
            }
            card = card.child(body);
        }
        card
    }

    fn collect_word_row(&self, scope: &str, index: usize, cx: &Context<Self>) -> Div {
        let p = self.p;
        let v = &self.vocabulary;
        let Some(word) = v.data.words.get(index) else {
            return div();
        };
        let id = word.id.clone();
        let phrase = word.phrase.clone();
        let hits = word.hits;
        let enabled = word.enabled;
        let learned = word.note.as_deref() == Some(LEARNED_VOCAB_NOTE);
        let active_none = v.data.active.is_none();
        let toggle_label = self.t(if enabled {
            "vocab.summary.disable"
        } else {
            "vocab.summary.enable"
        });
        let mut row_div = row()
            .w_full()
            .h(dp(38.))
            .px(dp(10.))
            .gap(dp(8.))
            .rounded(dp(10.))
            .border_1()
            .border_color(p.line.opacity(0.5))
            .bg(if enabled {
                p.bg
            } else {
                p.surface.opacity(0.85)
            })
            .child(
                icon(if learned { "sparkle" } else { "feather" }, 13., p.muted)
                    .flex_shrink_0(),
            )
            .child(
                label(phrase, 13., if enabled { p.text } else { p.muted })
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .when(!enabled, |d| d.line_through()),
            )
            .when(hits > 0, |d| {
                d.child(p.badge(SharedString::from(hits.to_string())))
            });
        if active_none {
            let toggle_id = id.clone();
            row_div = row_div.child(
                p.control(SharedString::from(format!(
                    "collect-toggle-{scope}-{index}"
                )))
                .h(dp(28.))
                .px(dp(8.))
                .border_1()
                .border_color(p.line.opacity(0.6))
                .bg(p.bg)
                .child(label(toggle_label, 12., p.secondary))
                .on_press(self.click(cx, move |s, _, cx| {
                    let core = s.desktop.core.clone();
                    let id = toggle_id.clone();
                    let next = !enabled;
                    s.work(
                        cx,
                        async move { Ok(core.set_vocabulary_enabled(&id, next)?) },
                        |s, result, cx| {
                            if let Err(error) = result {
                                s.toast(error.to_string(), true, cx);
                            }
                        },
                    );
                })),
            );
        }
        row_div
            .child(
                p.tool(
                    SharedString::from(format!("collect-edit-{scope}-{index}")),
                    "pencil",
                    self.t("vocab.edit"),
                )
                .on_press(self.click(cx, move |s, w, cx| s.edit_word(index, w, cx))),
            )
            .child(
                p.tool(
                    SharedString::from(format!("collect-delete-{scope}-{index}")),
                    "trash",
                    self.t("vocab.summary.delete"),
                )
                .on_press(
                    self.click(cx, move |s, w, cx| s.remove_words([id.clone()].into(), w, cx)),
                ),
            )
    }

    fn collect_phrase_row(&self, key: String, phrase: String, cx: &Context<Self>) -> Div {
        let p = self.p;
        let add_phrase = phrase.clone();
        row()
            .w_full()
            .h(dp(36.))
            .px(dp(10.))
            .gap(dp(8.))
            .rounded(dp(10.))
            .border_1()
            .border_color(p.line.opacity(0.4))
            .bg(p.surface.opacity(0.6))
            .child(icon("feather", 13., p.muted).flex_shrink_0())
            .child(
                label(phrase, 13., p.muted)
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden(),
            )
            .child(
                p.tool(
                    SharedString::from(format!("collect-add-phrase-{key}")),
                    "plus",
                    self.t("common.add"),
                )
                .on_press(self.click(cx, move |s, _, cx| {
                    let target = s.vocabulary.data.active.clone();
                    s.append_words(target, vec![add_phrase.clone()], 0, cx);
                })),
            )
    }

    fn add_collection_library(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(lib) = self
            .collection_libraries()
            .into_iter()
            .find(|l| l.id == id)
        else {
            return;
        };
        let phrases = lib.phrases;
        let total = phrases.len();
        let builtin = lib.builtin;
        let target = self.vocabulary.data.active.clone();
        let core = self.desktop.core.clone();
        let lib_id = id;
        self.work(
            cx,
            async move {
                if builtin {
                    let mut next = core.list_vocabulary_presets()?;
                    if next
                        .disabled_builtin_preset_ids
                        .iter()
                        .any(|d| *d == lib_id)
                    {
                        next.disabled_builtin_preset_ids.retain(|d| *d != lib_id);
                        core.save_vocabulary_presets(&next)?;
                    }
                }
                let added = core.append_vocabulary_phrases(target.as_deref(), phrases)?;
                Ok((added, total))
            },
            move |s, result, cx| match result {
                Ok((added, total)) => {
                    let skipped = total.saturating_sub(added);
                    s.toast(
                        s.lang.fmt(
                            "vocabGroups.importSummary",
                            &[
                                ("added", added.to_string()),
                                ("skipped", skipped.to_string()),
                            ],
                        ),
                        false,
                        cx,
                    );
                }
                Err(error) => s.toast(error.to_string(), true, cx),
            },
        );
    }

    fn remove_collection_library(&mut self, id: String, w: &mut Window, cx: &mut Context<Self>) {
        let Some(lib) = self
            .collection_libraries()
            .into_iter()
            .find(|l| l.id == id)
        else {
            return;
        };
        let builtin = lib.builtin;
        let lib_id = lib.id.clone();
        let phrases_lower: HashSet<String> = lib
            .phrases
            .iter()
            .map(|phrase| phrase.trim().to_lowercase())
            .collect();
        let active = self.vocabulary.data.active.clone();
        let active_is_group = active.as_deref() == Some(lib_id.as_str());
        let group = self.vocabulary.data.current().cloned();
        let ids: HashSet<String> = self
            .vocabulary
            .data
            .words
            .iter()
            .filter(|word| phrases_lower.contains(&word.phrase.trim().to_lowercase()))
            .map(|word| word.id.clone())
            .collect();
        let expected_custom = if builtin {
            None
        } else {
            self.vocabulary
                .data
                .preset_store
                .custom
                .iter()
                .find(|custom| custom.id == lib_id)
                .cloned()
        };
        let title = SharedString::from(format!(
            "{} · {}",
            self.t("vocab.summary.removeLibrary"),
            lib.name
        ));
        let message = collect_label(self.lang, "removeHint");
        self.destructive(
            title,
            message,
            self.t("common.delete"),
            w,
            cx,
            move |s, _, cx| {
                let core = s.desktop.core.clone();
                let ids = ids.clone();
                let phrases_lower = phrases_lower.clone();
                let group = group.clone();
                let expected_custom = expected_custom.clone();
                let lib_id = lib_id.clone();
                s.save_dialog(
                    cx,
                    async move {
                        if builtin {
                            let mut next = core.list_vocabulary_presets()?;
                            if !next.disabled_builtin_preset_ids.iter().any(|d| *d == lib_id) {
                                next.disabled_builtin_preset_ids.push(lib_id.clone());
                            }
                            core.save_vocabulary_presets(&next)?;
                        } else if let Some(custom) = expected_custom {
                            core.remove_vocabulary_group(custom)?;
                        }
                        if !active_is_group {
                            if let Some(group) = group {
                                let mut draft = group.clone();
                                draft.phrases.retain(|phrase| {
                                    !phrases_lower.contains(&phrase.trim().to_lowercase())
                                });
                                if draft.phrases != group.phrases {
                                    core.write_vocabulary_group(Some(group), draft)?;
                                }
                            } else if !ids.is_empty() {
                                core.remove_vocabulary_entries(&ids)?;
                            }
                        }
                        Ok::<(), anyhow::Error>(())
                    },
                    |s, _, cx| s.toast(s.t("common.deleted"), false, cx),
                );
            },
        );
    }
}

#[cfg(test)]
mod contract_tests {
    #[test]
    fn collect_library_header_wraps_metadata_and_actions() {
        let source = include_str!("collect.rs");
        let library_header = source
            .split("fn collect_library_card(")
            .nth(1)
            .expect("library card implementation")
            .split("fn collect_word_row(")
            .next()
            .expect("library card body");

        assert!(library_header.contains(".gap(dp(2.))"));
        assert!(library_header.contains(".flex_wrap()"));
        assert!(library_header.contains("collect_label(self.lang, \"removed\")"));
    }
}

