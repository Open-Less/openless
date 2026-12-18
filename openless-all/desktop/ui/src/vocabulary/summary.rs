//! 「输入法汇总」分区: whole-library browse/import/remove for professional
//! vocabularies (openless-core presets) plus the auto-collected learned-word
//! list (search / disable / delete), keeping user input habits visible.
use super::*;

impl Workspace {
    pub(crate) fn summary_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let search = self.input_search(
            "summary-search",
            self.t("vocab.summary.searchPlaceholder"),
            w,
            cx,
        );
        let query = self.input_value("summary-search", cx).trim().to_lowercase();
        let v = &self.vocabulary;
        let hits: Vec<&DictionaryEntry> = v
            .data
            .words
            .iter()
            .filter(|r| r.note.as_deref() == Some(LEARNED_VOCAB_NOTE))
            .filter(|r| query.is_empty() || r.phrase.to_lowercase().contains(&query))
            .collect();
        let builtin_ids: HashSet<String> = openless_core::builtin_vocab_presets()
            .into_iter()
            .map(|b| b.id)
            .collect();
        let disabled: HashSet<&str> = v
            .data
            .preset_store
            .disabled_builtin_preset_ids
            .iter()
            .map(String::as_str)
            .collect();
        let libraries: Vec<(&VocabPreset, bool)> = v
            .data
            .official
            .iter()
            .map(|preset| (preset, builtin_ids.contains(&preset.id)))
            .chain(
                v.data
                    .preset_store
                    .custom
                    .iter()
                    .filter(|g| !v.data.official.iter().any(|o| o.id == g.id))
                    .map(|preset| (preset, false)),
            )
            .filter(|(preset, _)| {
                query.is_empty()
                    || preset.name.to_lowercase().contains(&query)
                    || preset
                        .phrases
                        .iter()
                        .any(|phrase| phrase.to_lowercase().contains(&query))
            })
            .collect();

        let mut library_rows = col().gap(dp(6.));
        for (preset, builtin) in &libraries {
            let id = preset.id.clone();
            let is_disabled = *builtin && disabled.contains(id.as_str());
            let name = preset_label(preset, self.lang);
            let count = self.lang.fmt(
                "vocab.summary.words",
                &[("count", preset.phrases.len().to_string())],
            );
            // Label must match `toggle_summary_library`: a disabled builtin
            // re-imports on click; an enabled builtin is removed (disabled)
            // and a custom library is removed (group deleted).
            let (action_label, action_key) = if is_disabled {
                (self.t("vocab.summary.importLibrary"), "plus")
            } else {
                (self.t("vocab.summary.removeLibrary"), "trash")
            };
            library_rows = library_rows.child(
                row()
                    .id(SharedString::from(format!("summary-lib-{id}")))
                    .w_full()
                    .px(dp(12.))
                    .py(dp(9.))
                    .gap(dp(10.))
                    .rounded(dp(12.))
                    .border_1()
                    .border_color(p.line.opacity(0.6))
                    .bg(p.bg)
                    .child(
                        icon("book", 15., p.muted)
                            .flex_shrink_0(),
                    )
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .child(label(name.clone(), 14., p.text).overflow_hidden())
                            .child(
                                row()
                                    .gap(dp(6.))
                                    .child(p.badge(SharedString::from(count)))
                                    .child(p.badge(SharedString::from(
                                        self.t(if *builtin {
                                            "vocab.summary.builtin"
                                        } else {
                                            "vocab.summary.custom"
                                        }),
                                    ))),
                            ),
                    )
                    .child(
                        p.button(SharedString::from(format!("summary-lib-act-{id}")), action_label)
                            .child(icon(action_key, 13., p.ink))
                            .on_press(self.click(cx, move |s, _, cx| {
                                s.toggle_summary_library(id.clone(), cx)
                            })),
                    ),
            );
        }
        if libraries.is_empty() {
            library_rows = library_rows.child(paragraph(
                self.t("vocab.summary.emptySearch"),
                13.,
                p.muted,
            ));
        }

        let mut habit_rows = col().gap(dp(4.));
        for entry in &hits {
            let id = entry.id.clone();
            let phrase = entry.phrase.clone();
            let enabled = entry.enabled;
            habit_rows = habit_rows.child(
                row()
                    .id(SharedString::from(format!("summary-habit-{id}")))
                    .w_full()
                    .h(dp(40.))
                    .px(dp(11.))
                    .gap(dp(8.))
                    .rounded(dp(10.))
                    .border_1()
                    .border_color(p.line.opacity(0.5))
                    .bg(if enabled { p.bg } else { p.surface.opacity(0.85) })
                    .child(icon("sparkle", 13., p.muted).flex_shrink_0())
                    .child(
                        label(phrase.clone(), 13., p.text)
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .when(!enabled, |d| d.line_through()),
                    )
                    .when(entry.hits > 0, |d| {
                        d.child(p.badge(SharedString::from(entry.hits.to_string())))
                    })
                    .child(
                        p.button(SharedString::from(format!("summary-habit-toggle-{id}")), {
                            let label = self.t(if enabled {
                                "vocab.summary.disable"
                            } else {
                                "vocab.summary.enable"
                            });
                            SharedString::from(label.to_string())
                        })
                        .on_press(self.click(cx, {
                            let toggle_id = id.clone();
                            move |s, _, cx| {
                            let core = s.desktop.core.clone();
                            let id = toggle_id.clone();
                            s.work(
                                cx,
                                async move { Ok(core.set_vocabulary_enabled(&id, !enabled)?) },
                                |s, result, cx| {
                                    if let Err(e) = result {
                                        s.toast(e.to_string(), true, cx);
                                    }
                                },
                            );
                            }
                        })),
                    )
                    .child(
                        p.tool(SharedString::from(format!("summary-habit-del-{id}")), "trash", self.t("vocab.summary.delete"))
                            .on_press(self.click(cx, move |s, w, cx| {
                                s.remove_words([id.clone()].into(), w, cx)
                            })),
                    ),
            );
        }
        if hits.is_empty() {
            habit_rows = habit_rows.child(paragraph(
                self.t(if query.is_empty() {
                    "vocab.summary.emptyHabits"
                } else {
                    "vocab.summary.emptySearch"
                }),
                13.,
                p.muted,
            ));
        }

        let learned_total = self
            .vocabulary
            .data
            .words
            .iter()
            .filter(|r| r.note.as_deref() == Some(LEARNED_VOCAB_NOTE))
            .count();
        col()
            .size_full()
            .gap(dp(12.))
            .child(
                row()
                    .items_start()
                    .gap(dp(10.))
                    .child(p.heading(
                        self.t("vocab.kicker"),
                        self.t("vocab.summary.title"),
                        self.t("vocab.summary.desc"),
                    ))
                    .child(
                        row()
                            .gap(dp(8.))
                            .flex_shrink_0()
                            .child(p.badge(SharedString::from(
                                self.lang.fmt(
                                    "vocab.summary.habitsCount",
                                    &[("count", learned_total.to_string())],
                                ),
                            )))
                            .child(
                                p.button("summary-back", self.t("vocab.title"))
                                    .on_press(self.click(cx, move |s, _, cx| {
                                        s.vocabulary.summary_open = false;
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .w(dp(280.))
                    .flex_shrink_0()
                    .child(search),
            )
            .child(
                div()
                    .id("summary-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        col()
                            .gap(dp(16.))
                            .child(
                                col()
                                    .gap(dp(8.))
                                    .child(label(
                                        self.t("vocab.summary.library"),
                                        15.,
                                        p.text,
                                    ))
                                    .child(paragraph(
                                        self.t("vocab.summary.libraryHint"),
                                        12.5,
                                        p.muted,
                                    ))
                                    .child(library_rows),
                            )
                            .child(
                                col()
                                    .gap(dp(8.))
                                    .child(label(
                                        self.t("vocab.summary.habits"),
                                        15.,
                                        p.text,
                                    ))
                                    .child(paragraph(
                                        self.t("vocab.summary.habitsHint"),
                                        12.5,
                                        p.muted,
                                    ))
                                    .child(habit_rows),
                            ),
                    ),
            )
    }

    /// Import (append whole preset phrases into the active/default dictionary)
    /// or remove (disable builtin / drop custom group) one summary library.
    fn toggle_summary_library(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(preset) = self
            .vocabulary
            .data
            .official
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .or_else(|| {
                self.vocabulary
                    .data
                    .preset_store
                    .custom
                    .iter()
                    .find(|p| p.id == id)
                    .cloned()
            })
        else {
            return;
        };
        let builtin_ids: HashSet<String> = openless_core::builtin_vocab_presets()
            .into_iter()
            .map(|b| b.id)
            .collect();
        let builtin = builtin_ids.contains(id.as_str());
        let phrases = preset.phrases.clone();
        let target = self.vocabulary.data.active.clone();
        let store = self.vocabulary.data.preset_store.clone();
        let core = self.desktop.core.clone();
        if builtin {
            let already_disabled = store
                .disabled_builtin_preset_ids
                .iter()
                .any(|d| *d == id);
            if already_disabled {
                // Re-import: undisable + append phrases.
                self.work(
                    cx,
                    async move {
                        let mut next = core.list_vocabulary_presets()?;
                        next.disabled_builtin_preset_ids.retain(|d| *d != id);
                        core.save_vocabulary_presets(&next)?;
                        Ok(core.append_vocabulary_phrases(target.as_deref(), phrases)?)
                    },
                    move |s, result, cx| match result {
                        Ok(added) => {
                            s.toast(
                                s.lang.fmt(
                                    "vocabGroups.importSummary",
                                    &[
                                        ("added", added.to_string()),
                                        ("skipped", "0".into()),
                                    ],
                                ),
                                false,
                                cx,
                            );
                        }
                        Err(e) => s.toast(e.to_string(), true, cx),
                    },
                );
            } else {
                // Already imported/available: remove = disable this builtin.
                self.work(
                    cx,
                    async move {
                        let mut next = core.list_vocabulary_presets()?;
                        if !next
                            .disabled_builtin_preset_ids
                            .iter()
                            .any(|d| *d == id)
                        {
                            next.disabled_builtin_preset_ids.push(id.clone());
                        }
                        core.save_vocabulary_presets(&next)?;
                        Ok::<(), anyhow::Error>(())
                    },
                    |s, result, cx| {
                        if let Err(e) = result {
                            s.toast(e.to_string(), true, cx);
                        }
                    },
                );
            }
        } else {
            // Custom group (may also be a preset override): removing deletes the group.
            let expected = preset.clone();
            self.work(
                cx,
                async move { Ok(core.remove_vocabulary_group(expected)?) },
                |s, result, cx| {
                    if let Err(e) = result {
                        s.toast(e.to_string(), true, cx);
                    }
                },
            );
        }
    }
}
