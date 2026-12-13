use super::Desktop;
use gpui::{Context, Div, FontWeight, Window, div, prelude::*, px};
use gpui_component::input::Input;
use openless_core::language_catalog::{asr_language_code, catalog_entries, native_language_name};

fn canonical(value: &str) -> String {
    native_language_name(value).unwrap_or_else(|| value.trim().to_owned())
}

struct Language {
    name: String,
    label: String,
    visible: bool,
}

impl Language {
    fn full_name(&self) -> String {
        if self.name == self.label {
            self.label.clone()
        } else {
            format!("{} · {}", self.label, self.name)
        }
    }
}

impl Desktop {
    pub(super) fn languages(&self, window: &Window, cx: &Context<Self>) -> Div {
        let s = self.scale();
        let width = self.content_width(window);
        let stacked = width < 600. || window.viewport_size().width < px(880.);
        let prefs = self.backend.get_preferences();
        let query = self.input.read(cx).value().trim().to_lowercase();
        let query_name = native_language_name(&query);
        let working: Vec<_> = prefs
            .working_languages
            .iter()
            .map(|name| canonical(name))
            .collect();
        let target = canonical(&prefs.translation_target_language);
        let redundant = !target.is_empty() && working.len() == 1 && working[0] == target;
        let enabled = openless_core::style_packs::translation_effective(true, &target, &working);
        let mut catalog = catalog_entries();
        for name in working.iter().chain([&target]).chain(&self.data.languages) {
            let name = canonical(name);
            if !name.is_empty() && !catalog.iter().any(|(_, lang)| lang == &name) {
                catalog.push((String::new(), name));
            }
        }
        let mut options = catalog
            .into_iter()
            .map(|(code, name)| {
                let key = format!("languageNames.{code}");
                let translated = self.t(&key);
                let label = if code.is_empty() || translated == key {
                    name.clone()
                } else {
                    translated
                };
                let visible = query.is_empty()
                    || query_name.as_ref() == Some(&name)
                    || [&name, &code, &label]
                        .iter()
                        .any(|v| v.to_lowercase().contains(&query))
                    || asr_language_code(&name).is_some_and(|v| v.to_lowercase().contains(&query));
                Language {
                    name,
                    label,
                    visible,
                }
            })
            .collect::<Vec<_>>();
        options.sort_by_cached_key(|option| option.label.to_lowercase());
        let profile = self.backend.platform_profile();
        let trigger = prefs.dictation_hotkey.display_label(profile);
        let shortcut = if prefs.translation_hotkey.is_unassigned() {
            self.t("uiRefinement.unassigned")
        } else {
            prefs.translation_hotkey.display_label(profile)
        };
        let colors = self.colors;
        let toolbar = self
            .row()
            .gap(px(14. * s))
            .flex_wrap()
            .child(
                div()
                    .flex_1()
                    .max_w(px(440. * s))
                    .min_w(px(165. * s))
                    .child(
                        Input::new(&self.input)
                            .prefix(crate::assets::icon("search"))
                            .cleanable(true),
                    ),
            )
            .child(
                self.label(
                    self.t("translation.selectedLanguages")
                        .replace("{{count}}", &working.len().to_string()),
                ),
            );
        let left_width = if stacked {
            width
        } else {
            (width + 16.) * 7. / 12. - 16.
        };
        let columns = if left_width >= 470. {
            4
        } else if left_width >= 360. {
            3
        } else {
            2
        };
        let mut grid = div()
            .id(gpui::SharedString::from(format!("languages-{query}")))
            .flex()
            .flex_col()
            .gap(px(10. * s))
            .max_h(px(316. * s))
            .overflow_y_scroll();
        let matches = options.iter().filter(|o| o.visible).collect::<Vec<_>>();
        for (row, chunk) in matches.chunks(columns).enumerate() {
            let mut line = div().flex().gap(px(10. * s)).flex_shrink_0();
            for (i, language) in chunk.iter().enumerate() {
                let selected = working.contains(&language.name);
                let name = language.name.clone();
                let hint = language.full_name();
                line = line.child(
                    self.row()
                        .id(("working", row * columns + i))
                        .flex_1()
                        .tab_stop(true)
                        .cursor_pointer()
                        .min_h(px(54. * s))
                        .px(px(10. * s))
                        .py(px(8. * s))
                        .gap(px(8. * s))
                        .rounded(px(11. * s))
                        .bg(if selected {
                            colors.surface
                        } else {
                            colors.muted
                        })
                        .border_1()
                        .border_color(if selected { colors.bar } else { colors.muted })
                        .hover(move |style| style.bg(colors.surface).border_color(colors.bar))
                        .focus(move |style| style.border_color(colors.accent))
                        .tooltip(move |win, cx| {
                            gpui_component::tooltip::Tooltip::new(hint.clone()).build(win, cx)
                        })
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .text_size(px(12. * s))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .line_height(px(17. * s))
                                        .line_clamp(2)
                                        .child(language.label.clone()),
                                )
                                .when(language.name != language.label, |node| {
                                    node.child(
                                        self.label(name.clone())
                                            .mt(px(2. * s))
                                            .line_height(px(14. * s))
                                            .text_size(px(11. * s))
                                            .line_clamp(2),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .size(px(17. * s))
                                .rounded(px(5. * s))
                                .border_1()
                                .border_color(colors.bar)
                                .when(selected, |check| {
                                    check.bg(colors.secondary).child(
                                        crate::assets::icon("check")
                                            .size(px(12. * s))
                                            .text_color(colors.surface),
                                    )
                                }),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            let name = name.clone();
                            view.update_setting(cx, move |p| {
                                if p.working_languages.iter().any(|v| canonical(v) == name) {
                                    p.working_languages.retain(|v| canonical(v) != name);
                                } else {
                                    p.working_languages.push(name);
                                }
                            });
                        })),
                );
            }
            for _ in chunk.len()..columns {
                line = line.child(div().flex_1());
            }
            grid = grid.child(line);
        }
        if matches.is_empty() {
            grid = grid.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .py_6()
                    .child(self.label(self.t("translation.noMatchingLanguages")))
                    .child(self.button(
                        "reset-language-search",
                        self.t("emptyStates.clearSearch"),
                        cx,
                        |view, window, cx| {
                            view.input
                                .update(cx, |field, cx| field.set_value("", window, cx));
                        },
                    )),
            );
        }
        let title = |key: &str| {
            div()
                .text_size(px(13.5 * s))
                .font_weight(FontWeight::SEMIBOLD)
                .child(self.t(key))
        };
        let working_panel = self
            .card()
            .gap(px(12. * s))
            .w(px(left_width * s))
            .when(stacked, |node| node.w_full())
            .child(title("translation.working.title"))
            .child(self.label(self.t("translation.working.desc")))
            .child(grid)
            .child(
                self.label(self.t("translation.languageSupportHint"))
                    .line_height(px(18.6 * s)),
            );
        let disabled = self
            .t("translation.target.disabled")
            .replace("{{shortcut}}", &shortcut);
        let current = options
            .iter()
            .find(|o| o.name == target)
            .map(Language::full_name)
            .unwrap_or_else(|| disabled.clone());
        let mut choices = vec![(String::new(), disabled)];
        for option in options.iter().filter(|o| o.visible || o.name == target) {
            choices.push((option.name.clone(), option.full_name()));
        }
        let select = self.value_menu(
            "target-language",
            current,
            target,
            choices,
            cx,
            |view, value, cx| {
                let backend = view.backend.clone();
                view.perform(cx, async move {
                    backend.select_translation_target((!value.is_empty()).then_some(value))?;
                    Ok(())
                });
            },
        );
        let style = self
            .data
            .packs
            .iter()
            .find(|p| p.active && p.enabled)
            .or_else(|| {
                self.data
                    .packs
                    .iter()
                    .find(|p| p.enabled && p.id == prefs.active_style_pack_id)
            })
            .map(|p| self.pack_name(p))
            .unwrap_or_else(|| {
                self.t(if self.loading {
                    "common.loading"
                } else {
                    "translation.style.unavailable"
                })
            });
        let target_panel = self
            .card()
            .gap(px(12. * s))
            .when(!stacked, |node| node.flex_1())
            .child(
                self.row()
                    .justify_between()
                    .flex_wrap()
                    .child(title("translation.target.title"))
                    .child(
                        self.label(self.t(if enabled {
                            "translation.statusEnabled"
                        } else {
                            "translation.statusDisabled"
                        }))
                        .text_size(px(10.5 * s))
                        .font_weight(FontWeight::SEMIBOLD)
                        .px(px(8. * s))
                        .py(px(2. * s))
                        .rounded_md()
                        .bg(colors.muted)
                        .when(enabled, |node| {
                            node.bg(colors.accent.opacity(0.13))
                                .text_color(colors.accent)
                        }),
                    ),
            )
            .child(select)
            .child(
                self.row()
                    .justify_between()
                    .gap(px(12. * s))
                    .pt(px(12. * s))
                    .border_t_1()
                    .border_color(colors.line)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(title("translation.style.title"))
                            .child(self.label(self.t("translation.style.desc")).mt_1()),
                    )
                    .child(
                        self.label(style)
                            .max_w(gpui::relative(0.48))
                            .truncate()
                            .bg(colors.muted)
                            .rounded_full()
                            .px_2()
                            .py_1(),
                    ),
            )
            .when(redundant, |node| {
                node.child(
                    self.label(
                        self.t("translation.target.sameAsWorking")
                            .replace("{{shortcut}}", &shortcut),
                    )
                    .p_3()
                    .rounded_md()
                    .bg(colors.muted),
                )
            });
        let mut steps = self.card().child(title("translation.howto.title"));
        let step_columns = if width < 520. { 1 } else { 3 };
        for group in [1, 2, 3, 4, 5].chunks(step_columns) {
            let mut line = self.row().items_start().gap(px(16. * s));
            for index in group {
                let text = self
                    .t(&format!("translation.howto.step{index}"))
                    .replace("{{trigger}}", &trigger)
                    .replace("{{shortcut}}", &shortcut);
                line = line.child(
                    self.row()
                        .flex_1()
                        .items_start()
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_center()
                                .size(px(18. * s))
                                .line_height(px(18. * s))
                                .text_size(px(11. * s))
                                .rounded(px(5. * s))
                                .bg(colors.accent.opacity(0.13))
                                .text_color(colors.accent)
                                .child(index.to_string()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(colors.secondary)
                                .text_size(px(12.5 * s))
                                .line_height(px(19.4 * s))
                                .child(text),
                        ),
                );
            }
            for _ in group.len()..step_columns {
                line = line.child(div().flex_1());
            }
            steps = steps.child(line);
        }
        div()
            .flex()
            .flex_col()
            .gap(px(16. * s))
            .child(toolbar)
            .child(
                div()
                    .flex()
                    .gap(px(16. * s))
                    .when(stacked, |row| row.flex_col())
                    .child(working_panel)
                    .child(target_panel),
            )
            .child(steps)
    }
}
