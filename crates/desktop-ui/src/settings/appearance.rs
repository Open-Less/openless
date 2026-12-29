use crate::{
    locale::{LANGUAGES, Language},
    shell::Workspace,
    ui::{ScrollbarVisibility, space, type_size},
    widgets::*,
};
use gpui::{prelude::*, *};
pub(crate) use openless_application::desktop_files::{InterfaceBoot, Typography};
use std::collections::HashSet;

const SCROLLBARS: [(ScrollbarVisibility, &str); 4] = [
    (ScrollbarVisibility::System, "uiRefinement.scrollbarsSystem"),
    (
        ScrollbarVisibility::WhenScrolling,
        "uiRefinement.scrollbarsScrolling",
    ),
    (ScrollbarVisibility::Always, "uiRefinement.scrollbarsAlways"),
    (ScrollbarVisibility::Hidden, "uiRefinement.scrollbarsHidden"),
];

fn segments_fit(card_width: f32, text_widths: [f32; 3]) -> bool {
    let track = text_widths.into_iter().map(f32::ceil).sum::<f32>()
        + 6. * space::CONTROL
        + 4. * space::INSET;
    card_width >= 516. && track <= (card_width * 0.64).min(360.)
}

const FONTS: &[(&str, &str, &[&str])] = &[
    ("system", "", &[]),
    (
        "humanist",
        "Avenir Next · Aptos",
        &["Avenir Next", "Aptos", "Carlito"],
    ),
    (
        "cjk",
        "PingFang · Microsoft YaHei",
        &["PingFang SC", "Microsoft YaHei", "Noto Sans CJK SC"],
    ),
    (
        "serif",
        "New York · Georgia",
        &[
            "New York",
            "Georgia",
            "Songti SC",
            "Noto Serif",
            "DejaVu Serif",
        ],
    ),
    (
        "song",
        "Songti · SimSun",
        &["Songti SC", "SimSun", "Noto Serif CJK SC"],
    ),
    (
        "mono",
        "SF Mono · Cascadia Code",
        &["SF Mono", "Cascadia Code", "Consolas", "DejaVu Sans Mono"],
    ),
    (
        "menlo",
        "Menlo · Consolas",
        &["Menlo", "Consolas", "Liberation Mono"],
    ),
];

#[derive(Default)]
pub struct Appearance {
    stored: Typography,
    committed: Typography,
    pub(crate) fonts: Typefaces,
    installed: Option<HashSet<String>>,
    writing_font: bool,
    pub(crate) ui_write: bool,
    pub(crate) generation: u64,
    error: Option<SharedString>,
}
impl Appearance {
    pub(crate) fn scrollbar_visibility(&self) -> ScrollbarVisibility {
        self.stored.scrollbar_visibility
    }
    pub(crate) fn sidebar_groups(&self) -> [bool; 2] {
        self.stored.sidebar_groups
    }
    pub(crate) fn font_pending(&self) -> bool {
        self.writing_font
    }
    pub fn saving(&self) -> bool {
        self.writing_font || self.ui_write
    }
    pub(crate) fn apply(&mut self, value: Typography, cx: &App) {
        self.committed = value.clone();
        self.preview(value, cx);
    }
    fn preview(&mut self, value: Typography, cx: &App) {
        self.stored = value;
        let defaults = Typefaces::default();
        if self.stored.fonts == Typography::default().fonts {
            self.fonts = defaults;
            return;
        }
        let installed = self
            .installed
            .get_or_insert_with(|| cx.text_system().all_font_names().into_iter().collect());
        let resolve = |key: &str| {
            FONTS
                .iter()
                .find(|(id, _, _)| *id == key)
                .and_then(|(_, _, list)| {
                    list.iter().copied().find(|name| installed.contains(*name))
                })
        };
        let f = &self.stored.fonts;
        let ui = resolve(&f.ui).unwrap_or(defaults.ui);
        self.fonts = Typefaces {
            ui,
            body: resolve(&f.body).unwrap_or(ui),
            title: resolve(&f.title).unwrap_or(ui),
            numbers: resolve(&f.numbers).unwrap_or(ui),
            code: if f.code == "system" {
                ui
            } else {
                resolve(&f.code).unwrap_or(defaults.code)
            },
        };
    }
}

impl Workspace {
    pub(crate) fn save_sidebar_groups(&mut self, groups: [bool; 2], cx: &mut Context<Self>) {
        if groups != self.settings.appearance.stored.sidebar_groups {
            let mut next = self.settings.appearance.stored.clone();
            next.sidebar_groups = groups;
            self.change_typography(next, cx);
        }
    }

    fn change_typography(&mut self, value: Typography, cx: &mut Context<Self>) {
        self.settings.appearance.preview(value, cx);
        self.flush_typography(cx);
        cx.notify();
    }
    fn flush_typography(&mut self, cx: &mut Context<Self>) {
        let appearance = &mut self.settings.appearance;
        if appearance.writing_font || appearance.stored == appearance.committed {
            return;
        }
        appearance.writing_font = true;
        let dir = self.desktop.core.config().data_dir.clone();
        let value = appearance.stored.clone();
        let saved = value.clone();
        self.work(
            cx,
            async move { Ok(tokio::task::spawn_blocking(move || saved.write(&dir)).await??) },
            move |s, result, cx| {
                let err_msg = s.t("uiRefinement.storageError");
                let state = &mut s.settings.appearance;
                state.writing_font = false;
                if result.is_ok() {
                    state.committed = value;
                    state.error = None;
                } else if state.stored == value {
                    state.preview(state.committed.clone(), cx);
                    state.error = Some(err_msg);
                }
                s.flush_typography(cx);
                s.finish_save(cx);
            },
        );
    }
    pub(crate) fn apply_locale(&mut self, locale: String) {
        if self.locale != locale {
            self.ui.clear_all_searches();
        }
        self.locale = locale;
        self.lang = Language::new(&self.locale);
        gpui_component::set_locale(self.lang.code);
    }

    pub fn set_interface(&mut self, locale: String, scale: String, cx: &mut Context<Self>) {
        if self.locale == locale && self.scale == scale {
            return;
        }
        self.scale = scale;
        self.apply_locale(locale);
        self.sync_tray();
        self.update_remote(cx);
        self.settings.appearance.generation += 1;
        self.flush_interface(cx);
        cx.notify();
    }
    fn flush_interface(&mut self, cx: &mut Context<Self>) {
        if self.settings.appearance.ui_write {
            return;
        }
        self.settings.appearance.ui_write = true;
        let generation = self.settings.appearance.generation;
        let core = self.desktop.core.clone();
        let revision = self.revision.clone();
        let locale = self.locale.clone();
        let scale = self.scale.clone();
        let dir = core.config().data_dir.clone();
        let boot = InterfaceBoot {
            locale: locale.clone(),
            scale: scale.clone(),
        };
        let conflict_msg = self.t("desktop.interfaceConflict").to_string();
        self.work(
            cx,
            async move {
                let _ = tokio::task::spawn_blocking(move || boot.write(&dir)).await;
                core.sync_set_ui_preferences_checked(locale.clone(), scale.clone(), revision)
                    .await?;
                let latest = core.sync_ui_preferences_snapshot().await?;
                let wrote = serde_json::to_value(latest.preferences)?;
                anyhow::ensure!(
                    wrote["locale"] == locale && wrote["fontScale"] == scale,
                    "{conflict_msg}"
                );
                Ok(latest.revision)
            },
            move |s, result, cx| {
                s.settings.appearance.ui_write = false;
                match result {
                    Ok(revision) => {
                        s.revision = revision;
                        s.settings.appearance.error = None;
                        s.schedule_sync(cx);
                        if generation != s.settings.appearance.generation {
                            s.flush_interface(cx)
                        }
                    }
                    Err(error) => {
                        s.settings.appearance.error = Some(error.to_string().into());
                        s.reload(cx);
                    }
                }
                s.finish_save(cx)
            },
        )
    }
    fn appearance_choice(
        &self,
        id: &'static str,
        choices: [(SharedString, bool); 3],
        w: &Window,
        cx: &Context<Self>,
        change: impl Fn(&mut Self, usize, &mut Context<Self>) + Copy + 'static,
    ) -> AnyElement {
        let widths = choices.each_ref().map(|(text, _)| {
            self.p
                .text_width(w, text.clone(), type_size::SMALL, FontWeight::MEDIUM)
        });
        if segments_fit(super::settings_card_width(self.size.width), widths) {
            let segments = self.p.segments();
            return div()
                .id(id)
                .child(
                    segments
                        .track()
                        .children(
                            choices
                                .into_iter()
                                .enumerate()
                                .map(|(i, (text, selected))| {
                                    segments
                                        .item((id, i), text, selected)
                                        .on_press(self.click(cx, move |s, _, cx| change(s, i, cx)))
                                }),
                        ),
                )
                .into_any_element();
        }
        let selected = choices
            .iter()
            .find(|(_, selected)| *selected)
            .unwrap_or(&choices[0])
            .0
            .clone();
        self.picker(id, selected, choices.into(), cx, move |s, i, _, cx| {
            change(s, i, cx)
        })
    }

    pub(super) fn appearance_page(&self, w: &Window, cx: &Context<Self>) -> Div {
        let prefs = &self.prefs;
        let typography = &self.settings.appearance.stored;
        let p = self.p;
        let themes = [
            ("system", "settings.theme.system"),
            ("light", "settings.theme.light"),
            ("dark", "settings.theme.dark"),
        ];
        let current = serde_json::to_value(prefs.theme_mode).unwrap_or_default();
        let segments = p.segments();
        let mode = segments
            .track()
            .children(themes.into_iter().map(|(id, key)| {
                segments
                    .item(key, self.t(key), current == id)
                    .on_press(self.click(cx, move |s, _, cx| s.edit("/themeMode", id, cx)))
            }));
        let segments = p.segments();
        let scrollbars = segments
            .track()
            .min_w_0()
            .flex_shrink()
            .children(SCROLLBARS.map(|(value, key)| {
                let selected = value == typography.scrollbar_visibility;
                let text = self.t(key);
                segments
                    .option(key, text.clone(), selected)
                    .min_w_0()
                    .flex_shrink()
                    .px(dp(space::ITEM))
                    .child(p.truncated(
                        text,
                        type_size::SMALL,
                        FontWeight::MEDIUM,
                        if selected { p.ink } else { p.secondary },
                    ))
                    .on_press(self.click(cx, move |s, _, cx| {
                        let mut next = s.settings.appearance.stored.clone();
                        next.scrollbar_visibility = value;
                        s.change_typography(next, cx);
                    }))
            }));
        let fonts: Vec<_> = FONTS
            .iter()
            .map(|(id, name, _)| {
                (
                    if *id == "system" {
                        self.t("uiRefinement.native")
                    } else {
                        SharedString::from(*name)
                    },
                    *id == typography.fonts.ui,
                )
            })
            .collect();
        let current = fonts.iter().find(|e| e.1).unwrap_or(&fonts[0]).0.clone();
        let family = self.picker("font", current, fonts, cx, |s, index, _, cx| {
            let mut next = s.settings.appearance.stored.clone();
            let font = FONTS[index].0;
            let f = &mut next.fonts;
            f.ui = font.into();
            f.body = font.into();
            f.title = font.into();
            f.numbers = font.into();
            s.change_typography(next, cx)
        });
        let scales = [("small", "90%"), ("medium", "100%"), ("large", "110%")];
        let selected_scale = scales
            .iter()
            .position(|&(id, _)| id == self.scale)
            .unwrap_or(2);
        let size = self.appearance_choice(
            "scale",
            scales.map(|(id, label)| (label.into(), id == scales[selected_scale].0)),
            w,
            cx,
            move |s, i, cx| s.set_interface(s.locale.clone(), scales[i].0.into(), cx),
        );
        let widths = ["narrow", "comfortable", "wide"];
        let selected_width = widths
            .iter()
            .position(|&id| id == typography.width)
            .unwrap_or(1);
        let width = self.appearance_choice(
            "reading-width",
            widths.map(|id| {
                (
                    self.t(&format!("uiRefinement.{id}")),
                    id == widths[selected_width],
                )
            }),
            w,
            cx,
            move |s, i, cx| {
                let mut value = s.settings.appearance.stored.clone();
                value.width = widths[i].into();
                s.change_typography(value, cx)
            },
        );
        let mut locales = vec![(
            self.t("settings.language.followSystem"),
            self.locale == "system",
        )];
        locales.extend(
            LANGUAGES
                .iter()
                .map(|(code, name)| (SharedString::from(*name), *code == self.locale)),
        );
        let locale = self.picker(
            "locale",
            locales
                .iter()
                .find(|e| e.1)
                .unwrap_or(&locales[0])
                .0
                .clone(),
            locales,
            cx,
            |s, i, _, cx| {
                let code = if i == 0 { "system" } else { LANGUAGES[i - 1].0 };
                s.set_interface(code.into(), s.scale.clone(), cx)
            },
        );
        col()
            .gap(dp(space::GROUP))
            .child(crate::motion::Disclosure {
                id: "appearance-error".into(),
                body: self.settings.appearance.error.clone().map(|err| {
                    row()
                        .w_full()
                        .p(dp(12.))
                        .gap(dp(space::ITEM))
                        .rounded(radius::inner(radius::CARD_SM, space::CONTROL))
                        .bg(p.red.opacity(0.08))
                        .child(paragraph(err, 13., p.red).flex_1())
                }),
            })
            .child(
                self.group_card("settings.theme.title")
                    .child(self.setting("settings.theme.label", "", mode))
                    .child(p.divider())
                    .child(self.setting("uiRefinement.scrollbars", "", scrollbars))
                    .child(p.divider())
                    .child(self.switch_row(
                        "/showOverviewActivityHeatmap",
                        "settings.theme.activityHeatmapLabel",
                        "",
                        prefs.show_overview_activity_heatmap,
                        cx,
                    )),
            )
            .child(
                self.group_card("uiRefinement.typography")
                    .child(self.setting("uiRefinement.family", "uiRefinement.fontHint", family))
                    .child(p.divider())
                    .child(self.setting("uiRefinement.fontSize", "", size))
                    .child(p.divider())
                    .child(self.setting("uiRefinement.width", "", width)),
            )
            .child(
                self.group_card("settings.language.title")
                    .child(self.setting("settings.language.label", "", locale)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Appearance, HashSet, LANGUAGES, Language, SCROLLBARS, ScrollbarVisibility};

    #[test]
    fn short_choices_fit_at_standard_scales_and_fall_back_when_constrained() {
        for scale in [0.9, 1., 1.1] {
            let available = super::super::settings_card_width(1000. / scale);
            assert!(super::segments_fit(available, [32., 36., 36.]));
            assert!(super::segments_fit(available, [32., 75., 32.]));
            assert!(!super::segments_fit(available, [104., 144., 104.]));
        }
        assert!(!super::segments_fit(
            super::super::settings_card_width(760.),
            [32.; 3]
        ));
    }

    #[test]
    fn each_language_offers_four_distinct_scrollbar_options() {
        for &(code, _) in LANGUAGES {
            let lang = Language::new(code);
            assert!(
                lang.find("uiRefinement.scrollbars")
                    .is_some_and(|s| !s.is_empty())
            );
            let labels = SCROLLBARS.map(|(_, key)| lang.find(key).unwrap());
            assert!(labels.iter().all(|label| !label.is_empty()));
            assert_eq!(labels.iter().collect::<HashSet<_>>().len(), 4, "{code}");
        }
        assert_eq!(
            Appearance::default().scrollbar_visibility(),
            ScrollbarVisibility::System
        );
    }
}
