use super::Desktop;
use gpui::{Context, Div, FontWeight, div, prelude::*, px, relative};
use gpui_component::input::Input;
use openless_core::language_catalog::{catalog_entries, native_language_name};

impl Desktop {
    pub(super) fn languages(&self, cx: &Context<Self>) -> Div {
        let prefs = self.backend.get_preferences();
        let query = self.input.read(cx).value().trim().to_lowercase();
        let working: Vec<_> = prefs
            .working_languages
            .iter()
            .map(|name| native_language_name(name).unwrap_or_else(|| name.clone()))
            .collect();
        let active = native_language_name(&self.data.selected_language)
            .unwrap_or_else(|| self.data.selected_language.clone());
        let mut choices = catalog_entries();
        for language in working.iter().chain(&self.data.languages) {
            if !choices.iter().any(|(_, name)| name == language) {
                choices.push((String::new(), language.clone()));
            }
        }
        let mut options = Vec::new();
        for (code, name) in choices {
            let label = if code.is_empty() {
                name.clone()
            } else {
                self.t(&format!("languageNames.{code}"))
            };
            if [&label, &code, &name]
                .iter()
                .any(|s| s.to_lowercase().contains(&query))
            {
                options.push((label, name));
            }
        }
        options.sort_unstable();
        let scale = self.scale();
        let colors = self.colors;
        let mut grid = div()
            .id("working-languages")
            .flex()
            .flex_wrap()
            .content_start()
            .h(px(296. * scale))
            .overflow_y_scroll();
        let mut targets = div()
            .id("translation-language")
            .flex()
            .flex_col()
            .gap_1()
            .h(px(164. * scale))
            .overflow_y_scroll()
            .child(
                self.button(
                    "no-translation",
                    self.t("translation.target.disabled")
                        .replace("{{shortcut}}", "Shift"),
                    cx,
                    |view, _, cx| {
                        let backend = view.backend.clone();
                        view.perform(cx, async move {
                            backend.select_translation_target(None)?;
                            Ok(())
                        });
                    },
                )
                .justify_start()
                .when(active.is_empty(), |item| item.bg(colors.active)),
            );
        for (index, (label, language)) in options.iter().enumerate() {
            let checked = working.contains(language);
            let name = language.clone();
            let target = name.clone();
            let selected = active == name;
            grid = grid.child(
                div().w(relative(0.5)).p_1().child(
                    self.row()
                        .id(("working", index))
                        .tab_stop(true)
                        .cursor_pointer()
                        .rounded(px(11. * scale))
                        .px_3()
                        .h(px(52. * scale))
                        .bg(if checked {
                            colors.active
                        } else {
                            colors.surface
                        })
                        .hover(move |row| row.bg(colors.muted))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .child(div().truncate().child(label.clone()))
                                .when(name != *label, |row| {
                                    row.child(self.label(name.clone()).truncate())
                                }),
                        )
                        .when(checked, |row| row.child(crate::assets::icon("check")))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            let name = name.clone();
                            view.update_setting(cx, move |prefs| {
                                if checked {
                                    prefs.working_languages.retain(|value| {
                                        native_language_name(value).as_ref().unwrap_or(value)
                                            != &name
                                    });
                                } else if !prefs.working_languages.contains(&name) {
                                    prefs.working_languages.push(name);
                                }
                            });
                        })),
                ),
            );
            targets = targets.child(
                self.button(("target", index), label.clone(), cx, move |view, _, cx| {
                    let target = target.clone();
                    let backend = view.backend.clone();
                    view.perform(cx, async move {
                        backend.select_translation_target(Some(target))?;
                        Ok(())
                    });
                })
                .justify_start()
                .when(selected, |row| {
                    row.bg(colors.active).child(crate::assets::icon("check"))
                }),
            );
        }
        if options.is_empty() {
            grid = grid.child(self.label(self.t("translation.noMatchingLanguages")));
        }
        let shortcut = |binding: &openless_core::ShortcutBinding| {
            binding
                .modifiers
                .iter()
                .chain([&binding.primary])
                .cloned()
                .collect::<Vec<_>>()
                .join(" + ")
        };
        let trigger = shortcut(&prefs.dictation_hotkey);
        let key = shortcut(&prefs.translation_hotkey);
        let key = if key.is_empty() { "Shift" } else { &key };
        let redundant = working.len() == 1 && working[0] == active;
        let style = self
            .data
            .packs
            .iter()
            .find(|pack| pack.id == prefs.active_style_pack_id)
            .map(|pack| pack.name.clone())
            .unwrap_or_else(|| self.t("translation.style.unavailable"));
        let mut instructions = self.card().child(self.t("translation.howto.title"));
        for step in 1..=5 {
            instructions = instructions.child(
                self.row().child(self.label(step.to_string())).child(
                    self.t(&format!("translation.howto.step{step}"))
                        .replace("{{trigger}}", &trigger)
                        .replace("{{shortcut}}", key),
                ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.label(self.t("translation.desc")))
            .child(
                self.row()
                    .child(
                        div().w(px(300. * scale)).child(
                            Input::new(&self.input)
                                .cleanable(true)
                                .prefix(crate::assets::icon("search")),
                        ),
                    )
                    .child(
                        self.label(
                            self.t("translation.selectedLanguages")
                                .replace("{{count}}", &working.len().to_string()),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(
                        self.card()
                            .flex_1()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(self.t("translation.working.title")),
                            )
                            .child(self.label(self.t("translation.working.desc")))
                            .child(grid),
                    )
                    .child(
                        self.card()
                            .flex_1()
                            .child(
                                self.row()
                                    .justify_between()
                                    .child(self.t("translation.target.title"))
                                    .child(self.label(self.t(if active.is_empty() || redundant {
                                        "translation.statusDisabled"
                                    } else {
                                        "translation.statusEnabled"
                                    }))),
                            )
                            .child(self.label(self.t("translation.target.desc")))
                            .child(targets)
                            .when(redundant, |card| {
                                card.child(
                                    self.label(
                                        self.t("translation.target.sameAsWorking")
                                            .replace("{{shortcut}}", key),
                                    ),
                                )
                            })
                            .child(
                                self.row()
                                    .justify_between()
                                    .child(self.t("translation.style.title"))
                                    .child(self.label(style)),
                            )
                            .child(self.label(self.t("translation.style.desc"))),
                    ),
            )
            .child(instructions)
    }
}
