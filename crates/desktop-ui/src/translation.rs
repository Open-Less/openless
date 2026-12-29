use crate::{shell::Workspace, ui::OverlayScroll, widgets::*};
use gpui::{prelude::*, *};
use serde::Deserialize;
use std::{collections::HashMap, sync::LazyLock};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Language {
    native_name: SharedString,
    display_name: SharedString,
    label: SharedString,
    search_text: String,
}

#[derive(Default)]
pub(crate) struct TranslationCache {
    lang_code: &'static str,
    raw_working: Vec<String>,
    raw_target: String,
    raw_search: String,
    current: Vec<String>,
    target: String,
    extras: Vec<Language>,
    options: Vec<(SharedString, SharedString, String)>,
    filtered: Vec<usize>,
    scroll: UniformListScrollHandle,
}

impl TranslationCache {
    fn sync(
        &mut self,
        lang_code: &'static str,
        working: &[String],
        target_raw: &str,
        search_trimmed: &str,
    ) {
        let base_changed = self.lang_code != lang_code
            || self.raw_working.as_slice() != working
            || self.raw_target != target_raw;
        if base_changed {
            self.lang_code = lang_code;
            self.raw_working = working.to_vec();
            self.raw_target = target_raw.to_owned();
            self.current = working.iter().map(|s| native(s)).collect();
            self.target = native(target_raw);
            let base = &LANGUAGES[lang_code];
            self.extras.clear();
            for name in self.current.iter().chain(std::iter::once(&self.target)) {
                if name.is_empty()
                    || base
                        .iter()
                        .chain(&self.extras)
                        .any(|v| v.native_name.as_ref() == name)
                {
                    continue;
                }
                let title = SharedString::from(name.clone());
                self.extras.push(Language {
                    native_name: title.clone(),
                    display_name: title.clone(),
                    label: title,
                    search_text: fold(name),
                });
            }
            self.options.clear();
            self.options.reserve(self.extras.len() + base.len());
            for item in self.extras.iter().chain(base) {
                self.options.push((
                    item.native_name.clone(),
                    item.label.clone(),
                    item.search_text.clone(),
                ));
            }
        }
        if self.raw_search != search_trimmed {
            self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        if base_changed || self.raw_search != search_trimmed {
            self.raw_search.clear();
            self.raw_search.push_str(search_trimmed);
            let needle = fold(search_trimmed);
            let base = &LANGUAGES[lang_code];
            self.filtered.clear();
            for (idx, item) in self.extras.iter().chain(base).enumerate() {
                if needle.is_empty() || item.search_text.contains(&needle) {
                    self.filtered.push(idx);
                }
            }
        }
    }

    fn item(&self, idx: usize) -> Option<&Language> {
        if idx < self.extras.len() {
            self.extras.get(idx)
        } else {
            LANGUAGES[self.lang_code].get(idx - self.extras.len())
        }
    }
}

static LANGUAGES: LazyLock<HashMap<String, Vec<Language>>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/languages.json")))
        .expect("compiled language catalog")
});

fn native(value: &str) -> String {
    openless_core::language_catalog::native_language_name(value)
        .unwrap_or_else(|| value.trim().to_owned())
}
fn fold(s: &str) -> String {
    s.nfkd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

fn instruction_grid_columns(stacked_pref: bool, viewport_width_dp: f32, step_count: usize) -> u16 {
    if stacked_pref || viewport_width_dp <= 720. {
        1
    } else if step_count == 4 && viewport_width_dp < 1360. {
        2
    } else {
        step_count.clamp(1, 4) as u16
    }
}

impl Workspace {
    fn set_working_language(&mut self, name: &str, enabled: bool, cx: &mut Context<Self>) {
        let mut values = self.prefs.working_languages.clone();
        if enabled {
            if values.iter().any(|v| native(v) == name) {
                return;
            }
            values.push(name.to_owned());
        } else {
            values.retain(|v| native(v) != name);
        }
        self.edit("/workingLanguages", serde_json::json!(values), cx);
    }

    fn language_button(
        &self,
        language: &Language,
        checked: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let p = self.p;
        let name = language.native_name.clone();
        let value = name.clone();
        let switch = self.switch_control(
            ElementId::NamedChild(Box::new("working-language-switch".into()), name.clone()),
            language.label.clone(),
            checked,
            cx,
            move |s, enabled, _, cx| s.set_working_language(&value, enabled, cx),
        );
        row()
            .id(ElementId::NamedChild(
                Box::new("working-languages".into()),
                name.clone(),
            ))
            .w_full()
            .h_full()
            .min_h(dp(58.))
            .px(dp(8.))
            .gap(dp(8.))
            .rounded(radius::inner(radius::CARD, 16.))
            .when(checked, |d| d.bg(p.subtle))
            .hover(move |d| d.bg(p.surface))
            .active(move |d| d.bg(p.pressed_bg()))
            .cursor_pointer()
            .child(
                col()
                    .flex_1()
                    .gap(dp(2.))
                    .child(p.truncated(
                        language.display_name.clone(),
                        12.,
                        FontWeight::MEDIUM,
                        if checked { p.ink } else { p.text },
                    ))
                    .when(language.display_name != name, |d| {
                        d.child(p.truncated(name.clone(), 11., FontWeight::NORMAL, p.muted))
                    }),
            )
            .child(switch)
            .on_click(self.click(cx, move |s, _, cx| {
                s.set_working_language(&name, !checked, cx);
            }))
    }

    fn language_target(
        &self,
        options: Vec<(SharedString, SharedString, String)>,
        target: String,
        shortcut: &str,
        redundant: bool,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let enabled = !target.is_empty() && !redundant;
        let mut entries = vec![(
            self.lang.fmt(
                "translation.target.disabled",
                &[("shortcut", shortcut.to_owned())],
            ),
            target.is_empty(),
            Some("off disable none 关闭 禁用".to_owned()),
        )];
        entries.extend(options.iter().map(|(value, title, search)| {
            (
                title.clone(),
                value.as_ref() == target,
                Some(search.clone()),
            )
        }));
        let selected = entries
            .iter()
            .find(|(_, chosen, _)| *chosen)
            .map(|(text, _, _)| text.clone())
            .unwrap_or_else(|| target.clone().into());
        let id: ElementId = "translation-target".into();
        let name = self.t("translation.target.title");
        let select = self.picker_select_searchable(
            id,
            format!("{name} · {selected}").into(),
            selected,
            true,
            Some(p.bg),
            self.t("translation.searchLanguages"),
            entries,
            cx,
            move |s, index, _, cx| {
                let next = if index == 0 {
                    String::new()
                } else if let Some((value, _, _)) = options.get(index - 1) {
                    value.to_string()
                } else {
                    return;
                };
                if next != target {
                    s.edit("/translationTargetLanguage", next, cx);
                }
            },
        );
        let style = self
            .styles
            .iter()
            .find(|pack| pack.enabled && pack.id == self.prefs.active_style_pack_id)
            .or_else(|| self.styles.iter().find(|pack| pack.enabled && pack.active))
            .map_or_else(
                || self.t("translation.style.unavailable"),
                |pack| self.style_label(pack),
            );
        let warning = Hsla::from(rgb(if p.dark { 0xfbbf24 } else { 0xb45309 }));
        p.card()
            .gap(dp(12.))
            .child(
                row()
                    .justify_between()
                    .gap(dp(8.))
                    .child(
                        paragraph(name, 13.5, p.ink)
                            .font_weight(FontWeight::SEMIBOLD)
                            .flex_1(),
                    )
                    .child(
                        p.badge(self.t(if enabled {
                            "translation.statusEnabled"
                        } else {
                            "translation.statusDisabled"
                        }))
                        .text_size(dp(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .rounded_full()
                        .bg(if enabled {
                            Hsla::from(rgb(if p.dark { 0x283344 } else { 0xeff4ff }))
                        } else {
                            Hsla::from(rgb(if p.dark { 0x2f2f33 } else { 0xf0f0f1 }))
                        })
                        .text_color(if enabled {
                            p.blue
                        } else {
                            p.muted
                        }),
                    ),
            )
            .child(select)
            .child(
                row()
                    .pt(dp(12.))
                    .border_t_1()
                    .border_color(p.hairline())
                    .gap(dp(12.))
                    .child(
                        col()
                            .gap(dp(2.))
                            .flex_1()
                            .child(
                                paragraph(self.t("translation.style.title"), 12.5, p.text)
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(p.body(self.t("translation.style.desc"), 12., p.muted)),
                    )
                    .child(
                        row()
                            .id("translation-pack")
                            .max_w(relative(0.47))
                            .rounded_full()
                            .bg(rgb(if p.dark { 0x283344 } else { 0xeff4ff }))
                            .px(dp(8.))
                            .py(dp(4.))
                            .child(p.truncated(style, 11.5, FontWeight::SEMIBOLD, p.blue)),
                    ),
            )
            .child(crate::motion::Disclosure {
                id: "translation-redundant-warning".into(),
                body: redundant.then(|| {
                    div().pt(dp(4.)).child(
                        p.body(
                            self.lang.fmt(
                                "translation.target.sameAsWorking",
                                &[("shortcut", shortcut.to_owned())],
                            ),
                            12.,
                            warning,
                        )
                        .rounded(radius::inner(radius::CARD, 16.))
                        .px(dp(12.))
                        .py(dp(8.))
                        .bg(warning.opacity(0.08)),
                    )
                }),
            })
    }

    pub fn translation_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> OverlayScroll {
        let p = self.p;
        let l = self.lang;
        let query = self.input_search("search", self.t("translation.searchLanguages"), window, cx);
        let search = self.input_value("search", cx);
        let search_trimmed = search.trim().to_owned();
        self.translation_cache.sync(
            l.code,
            &self.prefs.working_languages,
            &self.prefs.translation_target_language,
            &search_trimmed,
        );
        let current_len = self.translation_cache.current.len();
        let target = self.translation_cache.target.clone();
        let redundant =
            !target.is_empty() && current_len == 1 && self.translation_cache.current[0] == target;
        let shortcut = self.lang.shortcut(&self.prefs.translation_hotkey);
        let stacked = self.prefs.stacked_row_layout || self.size.width <= 880.;
        let inner = self.size.width - crate::shell::SIDEBAR_WIDTH_DP - 48.;
        let pane = if stacked {
            inner
        } else {
            (inner + 16.) * 7. / 12. - 16.
        };
        let min_tile = if matches!(l.code, "zh-CN" | "zh-TW" | "ko" | "ja") {
            128.
        } else {
            176.
        };
        let columns = if self.prefs.stacked_row_layout {
            1
        } else {
            (((pane - 34. + 16.) / (min_tile + 16.)).floor() as u16).clamp(1, 4)
        };
        let options = self.translation_cache.options.clone();
        let count = self.translation_cache.filtered.len();
        let grid_body: AnyElement = if count == 0 {
            div()
                .w_full()
                .py(dp(8.))
                .child(
                    self.empty_state(
                        "translation-langs-no-results",
                        EmptySize::Card,
                        EmptyKind::NoResults,
                        l.fmt(
                            "emptyStates.noResults.languagesTitle",
                            &[("query", search_trimmed)],
                        ),
                    )
                    .icon("search")
                    .primary(EmptyAction::new(
                        "clear-languages",
                        self.t("emptyStates.clearSearch"),
                        self.click(cx, |s, w, cx| {
                            let input =
                                s.watch_input("search", s.t("translation.searchLanguages"), w, cx);
                            input.update(cx, |i, cx| {
                                i.set_value("", w, cx);
                                i.focus(w, cx);
                            });
                        }),
                    )),
                )
                .into_any_element()
        } else {
            let cols = columns as usize;
            let row_count = count.div_ceil(cols);
            let languages = uniform_list(
                "languages",
                row_count,
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    let cache = &s.translation_cache;
                    range
                        .map(|row_idx| {
                            let start = row_idx * cols;
                            let end = (start + cols).min(cache.filtered.len());
                            div()
                                .grid()
                                .w_full()
                                .grid_cols(columns)
                                .gap(dp(16.))
                                .h(dp(74.))
                                .pb(dp(16.))
                                .children((start..end).filter_map(|pos| {
                                    let idx = cache.filtered[pos];
                                    let item = cache.item(idx)?;
                                    let checked = cache
                                        .current
                                        .iter()
                                        .any(|name| name == item.native_name.as_ref());
                                    Some(s.language_button(item, checked, cx))
                                }))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .with_item_height(dp(74.).to_pixels(window.rem_size()));
            OverlayScroll::uniform(
                "language-grid",
                p,
                languages,
                self.translation_cache.scroll.clone(),
            )
            .surface(p.card)
            .into_any_element()
        };
        let working = p
            .card()
            .col_span(if stacked { 1 } else { 7 })
            .child(
                paragraph(self.t("translation.working.title"), 13.5, p.ink)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                p.body(self.t("translation.working.desc"), 12., p.muted)
                    .mt(dp(6.))
                    .mb(dp(12.)),
            )
            .child(
                div()
                    .hover_group("translation-langs")
                    .w_full()
                    .min_h_0()
                    .p(dp(1.))
                    .h(dp(316.))
                    .child(grid_body),
            )
            .child(
                p.body(self.t("translation.languageSupportHint"), 12., p.muted)
                    .mt(dp(12.)),
            );
        let needs_target = target.is_empty() || redundant;
        let target = self
            .language_target(options, target, &shortcut, redundant, cx)
            .col_span(if stacked { 1 } else { 5 });
        let binding = l.shortcut(&self.prefs.dictation_hotkey);
        let mut steps = Vec::with_capacity(4);
        steps.push(l.t("translation.howto.step1"));
        use openless_core::HotkeyMode;
        let usage = match self.prefs.hotkey.mode {
            HotkeyMode::Hold => "hotkey.usageHold",
            HotkeyMode::Auto => "hotkey.usageAuto",
            _ => "hotkey.usageToggle",
        };
        if self.prefs.dictation_hotkey.is_unassigned()
            || self.prefs.translation_hotkey.is_unassigned()
        {
            steps.push(l.t("desktop.configureShortcuts"));
        } else {
            steps.push(l.fmt(usage, &[("trigger", binding)]));
            let taps = self.prefs.translation_shift_tap_count();
            let shift = self
                .prefs
                .translation_hotkey
                .primary
                .eq_ignore_ascii_case("shift")
                && self.prefs.translation_hotkey.modifiers.is_empty();
            let instruction = if taps > 1 && shift {
                l.fmt(
                    "desktop.translationTaps",
                    &[("shortcut", shortcut), ("count", taps.to_string())],
                )
            } else {
                l.fmt("translation.howto.step3", &[("shortcut", shortcut)])
            };
            steps.push(instruction);
            steps.push(l.t("translation.howto.step5"));
        }
        let instructions = p
            .card()
            .flex_shrink_0()
            .child(
                label(self.t("translation.howto.title"), 13.5, p.ink)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(crate::motion::Disclosure {
                id: "translation-target-hint".into(),
                body: needs_target.then(|| {
                    div()
                        .pt(dp(10.))
                        .child(p.body(l.t("desktop.translationTarget"), 12.5, p.muted))
                }),
            })
            .child(
                div()
                    .pt(dp(12.))
                    .grid()
                    .w_full()
                    .grid_cols(instruction_grid_columns(
                        self.prefs.stacked_row_layout,
                        self.size.width,
                        steps.len(),
                    ))
                    .gap(dp(16.))
                    .children(steps.into_iter().enumerate().map(|(i, instruction)| {
                        row()
                            .items_start()
                            .gap(dp(8.))
                            .child(
                                row()
                                    .size(dp(18.))
                                    .justify_center()
                                    .mt(dp(1.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(rgb(if p.dark { 0x283344 } else { 0xeff4ff }))
                                    .child(
                                        p.numeric((i + 1).to_string(), 11., p.blue)
                                            .font_weight(FontWeight::SEMIBOLD),
                                    ),
                            )
                            .child(p.body(instruction, 12.5, p.text).flex_1())
                    })),
            );
        let selected_label = l.count("translation.selectedLanguages", current_len);
        let selected_min_w = p
            .text_width(
                window,
                l.count("translation.selectedLanguages", 99),
                12.,
                FontWeight::NORMAL,
            )
            .max(p.text_width(
                window,
                l.count("translation.selectedLanguages", 1),
                12.,
                FontWeight::NORMAL,
            ))
            .ceil();
        let body =
            col()
                .gap(dp(12.))
                .child(
                    p.heading("", self.t("translation.title"), self.t("translation.desc"))
                        .flex_none()
                        .mb(dp(12.)),
                )
                .child(
                    row()
                        .flex_shrink_0()
                        .gap(dp(14.))
                        .flex_wrap()
                        .child(
                            div()
                                .flex_auto()
                                .flex_grow()
                                .min_w_0()
                                .flex_basis(dp(240.))
                                .max_w(dp(440.))
                                .child(query),
                        )
                        .child(
                            p.numeric(selected_label, 12., p.muted)
                                .min_w(dp(selected_min_w)),
                        )
                        .child(
                            label(self.t("common.saving"), 12., p.muted)
                                .opacity(if self.saving() { 1. } else { 0. }),
                        ),
                )
                .child(
                    div()
                        .grid()
                        .w_full()
                        .grid_cols(if stacked { 1 } else { 12 })
                        .gap(dp(16.))
                        .flex_shrink_0()
                        .child(working)
                        .child(target),
                )
                .child(instructions);
        OverlayScroll::new("translator", p, body)
    }
}

#[cfg(test)]
mod tests {
    use super::instruction_grid_columns;

    #[test]
    fn only_a_changed_search_resets_the_language_grid() {
        let mut cache = super::TranslationCache::default();
        cache.sync("en", &[], "", "");
        cache.scroll.scroll_to_item(9, gpui::ScrollStrategy::Top);
        cache.sync("en", &["English".into()], "French", "");
        assert_eq!(
            cache
                .scroll
                .0
                .borrow()
                .deferred_scroll_to_item
                .unwrap()
                .item_index,
            9
        );
        cache.sync("en", &["English".into()], "French", "french");
        assert_eq!(
            cache
                .scroll
                .0
                .borrow()
                .deferred_scroll_to_item
                .unwrap()
                .item_index,
            0
        );
        assert!(!cache.filtered.is_empty());
    }

    #[test]
    fn instruction_steps_avoid_orphaned_fourth_step() {
        assert_eq!(instruction_grid_columns(true, 1440., 4), 1);
        assert_eq!(instruction_grid_columns(false, 700., 4), 1);
        assert_eq!(instruction_grid_columns(false, 1200., 4), 2);
        assert_eq!(instruction_grid_columns(false, 1440., 4), 4);
        assert_eq!(instruction_grid_columns(false, 1200., 2), 2);
    }
}
